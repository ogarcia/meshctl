// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The MeshCore driver: keeps a companion radio connected and its mesh in the
//! same [`MeshState`] the Meshtastic one keeps, so that nothing above this
//! module has to know which of the two a radio speaks.
//!
//! Where MeshCore differs, it is made to fit here:
//!
//! - Nodes are the **contacts** the radio keeps, each known by a public key.
//!   The first four bytes of the key stand for the node number everything
//!   else uses; the whole key stays here, for sending to it.
//! - A **channel message** carries no sender. Clients write their name into
//!   the text, `NAME: message`, and that is where it is read back from.
//! - Messages are **pulled**: the radio announces it has some, and is asked
//!   for them one by one. Those that arrived while nobody was connected were
//!   announced to nobody, and are drained on connecting.
//! - A **direct message** is acknowledged with a tag the radio gives when it
//!   takes the message; a channel message is not acknowledged at all.
//!
//! The protocol itself is in [`protocol`]; what this module knows of how it
//! behaves it learned from loratrix and coresplitter, which have been running
//! against real radios.

pub mod answers;
pub mod protocol;
pub mod raw;

use crate::link::{self, Framing, Link, Transport};
use crate::mesh::{
    Ack, AckWay, BROADCAST, Channel, ContactPath, Event, LinkState, LocalNode, MeshState, Node,
    Position, TextMessage, User,
};
use crate::radio::{
    AdminError, CLOCK_SLACK, HOST_CLOCK_SINCE, Mesh, OutgoingText, RECONNECT_MAX, RECONNECT_MIN,
    REREAD_INTERVAL, STABLE_SESSION, SendError, Sent, now,
};
use protocol::{
    Access, ChannelMessage, Contact, ContactMessage, DeviceInfo, LoggedIn, Response, SelfInfo,
    Stats, command,
};
use std::collections::{HashMap, VecDeque};
use std::hash::{BuildHasher, DefaultHasher, Hash, Hasher};
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::Instant;

/// The port a MeshCore companion radio serves on over the network.
pub const DEFAULT_TCP_PORT: u16 = 5000;

/// What the radio is told it is talking to: the firmware prints it, as the
/// app that connected.
const APP_NAME: &str = "meshctl";

/// How many channel slots to look at when the radio does not say.
const CHANNELS_DEFAULT: u8 = 8;

/// How long the radio has to answer a command.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(10);

/// How long the radio has to send every contact it keeps: hundreds of them,
/// one frame each.
const CONTACTS_TIMEOUT: Duration = Duration::from_secs(60);

/// How long after a contact is heard of to read the contacts again: adverts
/// come in bursts, and each read returns every contact that changed.
const CONTACTS_SETTLE: Duration = Duration::from_secs(2);

/// What the radio's path length says for a path it does not know.
const NO_PATH: u8 = 0xff;

/// The longest text a MeshCore radio sends, in bytes: ten of its cipher's
/// blocks, as its firmware has it (`MAX_TEXT_LEN`). Shorter than Meshtastic's.
pub const MAX_TEXT_BYTES: usize = 160;

/// The longest text a MeshCore radio sends where it goes: to a node, all of
/// [`MAX_TEXT_BYTES`]; on a channel, what its name and a `": "` before
/// it leave, as the radio writes them in front, cutting what does not fit.
pub fn text_bytes(channel_sender: Option<&str>) -> usize {
    match channel_sender {
        Some(name) => MAX_TEXT_BYTES.saturating_sub(name.len() + 2),
        None => MAX_TEXT_BYTES,
    }
}

/// A radio's own settings, as it says them, and as they are changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settings {
    /// What it advertises itself as.
    pub name: String,
    /// Where it says it is, in millionths of a degree; both zero for
    /// nowhere.
    pub lat: i32,
    pub lon: i32,
    /// In kHz.
    pub frequency: u32,
    /// In Hz.
    pub bandwidth: u32,
    pub spreading_factor: u8,
    pub coding_rate: u8,
    /// In dBm.
    pub tx_power: i8,
    /// The most its board allows, in dBm; not changed.
    pub max_tx_power: u8,
    /// Whether it repeats as well; none on firmware without it.
    pub repeat: Option<bool>,
    /// Whether contacts are added only by hand.
    pub manual_add: bool,
    /// Who it shares telemetry with, two bits each: base, location (<< 2)
    /// and environment (<< 4); 0 nobody, 1 those flagged, 2 anyone.
    pub telemetry: u8,
    /// 0 its adverts say nothing of where it is, 1 they say.
    pub location_policy: u8,
    /// Extra acknowledgements it sends.
    pub multi_acks: u8,
    /// How many bytes each hop's hash takes in what it sends, less one;
    /// none on firmware without it.
    pub path_hash_mode: Option<u8>,
    /// Its receive delay base and airtime factor, in thousandths.
    pub tuning: Option<(u32, u32)>,
    /// Which kinds of contact it adds by itself while contacts are added by
    /// hand, and whether it overwrites the oldest, as bits; and up to how far.
    pub autoadd: Option<(u8, u8)>,
    /// The frequency ranges it repeats on, in kHz; not changed.
    pub repeat_frequencies: Vec<(u32, u32)>,
    /// The region what it floods is scoped to, name and key, or none; none
    /// at all on firmware without it.
    pub default_scope: Option<Option<(String, [u8; 16])>>,
    /// Whether its GPS is on, which then says where it is; none on a radio
    /// with no GPS, or firmware without it.
    pub gps: Option<bool>,
    /// What only its console tells and takes, from firmware 14 on: none of
    /// it before, and none of what its board has not.
    pub console: Console,
    /// The PIN its Bluetooth pairs with, 0 for the one it is built with;
    /// none on firmware that does not say it.
    pub pin: Option<u32>,
}

/// A MeshCore radio's settings that only its console tells and takes, each
/// none where it does not: on firmware before 14, or a board without it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Console {
    /// How long it waits before repeating what is flooded, and what is
    /// sent directly, as a factor of its airtime, in thousandths.
    pub tx_delay: Option<u32>,
    pub direct_tx_delay: Option<u32>,
    /// Whether it listens before it sends (channel activity detection).
    pub cad: Option<bool>,
    /// How loud interference has to be for it to wait before sending, in
    /// dB over the noise floor; 0, never.
    pub interference: Option<u8>,
    /// How often its receiver's gain is set again, in seconds; 0, never.
    pub agc_reset: Option<u16>,
    /// Whether its receiver's boosted gain is on.
    pub rx_gain: Option<bool>,
    /// How often its GPS looks for where it is, in seconds; 0, all the
    /// time. Only with a GPS.
    pub gps_period: Option<u32>,
    /// How long its GPS looks the first time before it gives up, in
    /// seconds; 0, for as long as it takes. Only with a GPS.
    pub gps_first_fix: Option<u32>,
    /// Whether its buzzer sounds; only on a board with one.
    pub buzzer: Option<bool>,
    /// What its battery's reading is multiplied by, in thousandths; only
    /// on a board that lets it be set.
    pub adc_multiplier: Option<u32>,
    /// The name its Bluetooth is seen by.
    pub ble_name: Option<String>,
}

impl Console {
    /// The console's lines that set what differs from `now`, in an order
    /// that does not undo itself: its GPS's period turns the GPS on, so it
    /// goes only while the GPS is to be on. Each with the setting it sets,
    /// as the API names it, to say which one the radio would not take.
    pub fn commands(&self, now: &Self, gps_on: bool) -> Vec<(&'static str, String)> {
        let mut lines = Vec::new();
        let mut set = |what: &'static str, line: Option<String>| {
            lines.extend(line.map(|line| (what, line)));
        };
        fn differs<T: PartialEq>(a: &Option<T>, b: &Option<T>) -> bool {
            a.is_some() && a != b
        }
        let on = |b: bool| if b { "on" } else { "off" };
        if differs(&self.tx_delay, &now.tx_delay) {
            set(
                "tx_delay",
                self.tx_delay.map(|v| format!("set txdelay {}", decimal(v))),
            );
        }
        if differs(&self.direct_tx_delay, &now.direct_tx_delay) {
            set(
                "direct_tx_delay",
                self.direct_tx_delay
                    .map(|v| format!("set direct.txdelay {}", decimal(v))),
            );
        }
        if differs(&self.cad, &now.cad) {
            set("cad", self.cad.map(|v| format!("set cad {}", on(v))));
        }
        if differs(&self.interference, &now.interference) {
            set(
                "interference",
                self.interference.map(|v| format!("set int.thresh {v}")),
            );
        }
        if differs(&self.agc_reset, &now.agc_reset) {
            set(
                "agc_reset",
                self.agc_reset
                    .map(|v| format!("set agc.reset.interval {v}")),
            );
        }
        if differs(&self.rx_gain, &now.rx_gain) {
            set(
                "rx_gain",
                self.rx_gain.map(|v| format!("set radio.rxgain {}", on(v))),
            );
        }
        if gps_on && differs(&self.gps_period, &now.gps_period) {
            set(
                "gps_period",
                self.gps_period.map(|v| format!("gps period {v}")),
            );
        }
        if differs(&self.gps_first_fix, &now.gps_first_fix) {
            set(
                "gps_first_fix",
                self.gps_first_fix.map(|v| format!("gps firstfix {v}")),
            );
        }
        if differs(&self.buzzer, &now.buzzer) {
            set(
                "buzzer",
                self.buzzer.map(|v| format!("set buzzer {}", on(v))),
            );
        }
        if differs(&self.adc_multiplier, &now.adc_multiplier) {
            set(
                "adc_multiplier",
                self.adc_multiplier
                    .map(|v| format!("set adc.multiplier {}", decimal(v))),
            );
        }
        if self.ble_name != now.ble_name
            && let Some(name) = &self.ble_name
        {
            // Empty, back to the one made of its name.
            set(
                "bluetooth_name",
                Some(if name.is_empty() {
                    "set ble.name".to_owned()
                } else {
                    format!("set ble.name {name}")
                }),
            );
        }
        lines
    }
}

/// Thousandths as the console takes a number: `0.5`, `2`, `1.125`.
fn decimal(thousandths: u32) -> String {
    let whole = thousandths / 1000;
    let rest = thousandths % 1000;
    if rest == 0 {
        whole.to_string()
    } else {
        format!("{whole}.{rest:03}")
            .trim_end_matches('0')
            .to_owned()
    }
}

/// What a console's `get` says, without its `> `; none for anything else,
/// as an error or a command it does not know.
pub fn said(reply: &str) -> Option<&str> {
    reply.strip_prefix("> ").map(str::trim)
}

/// A number a console says, as thousandths: `0.5` is 500.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn thousandths_said(text: &str) -> Option<u32> {
    let value: f64 = text.parse().ok()?;
    (value >= 0.0).then(|| (value * 1000.0).round() as u32)
}

/// The number a console says first, before what it adds: `0 (continuous)`.
fn number_said<T: std::str::FromStr>(text: &str) -> Option<T> {
    text.split_whitespace().next()?.parse().ok()
}

/// `on` or `off`, as a console says them.
fn switch_said(text: &str) -> Option<bool> {
    match text {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    }
}

/// The frequencies a client repeats on, in kHz, where the radio does not say.
const REPEAT_FREQUENCIES: [(u32, u32); 3] =
    [(433_000, 433_000), (869_495, 869_495), (918_000, 918_000)];

impl Settings {
    fn from(me: &SelfInfo, device: Option<&DeviceInfo>, extras: Extras) -> Self {
        Self {
            name: me.name.clone(),
            lat: me.lat,
            lon: me.lon,
            frequency: me.frequency,
            bandwidth: me.bandwidth,
            spreading_factor: me.spreading_factor,
            coding_rate: me.coding_rate,
            tx_power: me.tx_power,
            max_tx_power: me.max_tx_power,
            repeat: device.and_then(|d| d.repeat),
            manual_add: me.manual_add,
            telemetry: me.telemetry,
            location_policy: me.location_policy,
            multi_acks: me.multi_acks,
            path_hash_mode: device.and_then(|d| d.path_hash_mode),
            tuning: extras.tuning,
            autoadd: extras.autoadd,
            repeat_frequencies: extras
                .repeat_frequencies
                .unwrap_or_else(|| REPEAT_FREQUENCIES.to_vec()),
            default_scope: extras.default_scope,
            gps: extras.gps,
            console: extras.console,
            pin: device.and_then(|d| d.pin),
        }
    }
}

/// The settings a radio answers each on its own, as it says them; none of
/// those its firmware does not have.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Extras {
    /// Its receive delay base and airtime factor, in thousandths.
    pub tuning: Option<(u32, u32)>,
    /// Which kinds of contact it adds by itself, as bits, and up to how far.
    pub autoadd: Option<(u8, u8)>,
    /// The frequency ranges it repeats on, in kHz.
    pub repeat_frequencies: Option<Vec<(u32, u32)>>,
    /// The region what it floods is scoped to, name and key, or none.
    pub default_scope: Option<Option<(String, [u8; 16])>>,
    /// Whether its GPS is on.
    pub gps: Option<bool>,
    /// What only its console tells.
    pub console: Console,
}

/// A MeshCore radio's channels: how many slots it has, and each set one's
/// 128-bit secret, by its slot.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Channels {
    pub slots: u8,
    pub secrets: std::collections::BTreeMap<u32, [u8; 16]>,
}

/// What a MeshCore radio keeps that is worth a copy, as read from it: its
/// identity, unless its firmware keeps it in; its settings; its channels, by
/// slot; and its favourite contacts, whole.
#[derive(Clone, PartialEq)]
pub struct Backup {
    pub private_key: Option<[u8; 64]>,
    pub settings: Settings,
    pub channels: Vec<(u8, String, [u8; 16])>,
    pub favorites: Vec<Contact>,
}

impl std::fmt::Debug for Backup {
    // Never printed whole, its key and secrets, into a log.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Backup")
            .field("private_key", &self.private_key.is_some())
            .field("channels", &self.channels.len())
            .field("favorites", &self.favorites.len())
            .finish_non_exhaustive()
    }
}

/// The secret of the channel every MeshCore radio comes with, `Public`.
pub const PUBLIC_SECRET: [u8; 16] = [
    0x8b, 0x33, 0x87, 0xe9, 0xc5, 0xcd, 0xea, 0x6a, 0xc9, 0xe5, 0xed, 0xba, 0xa1, 0x15, 0xcd, 0x72,
];

/// A radio's figures, asked for: each as its firmware gives it, none of a
/// kind it does not.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Status {
    pub battery_mv: Option<u16>,
    pub storage_used_kb: Option<u32>,
    pub storage_total_kb: Option<u32>,
    pub core: Option<Stats>,
    pub radio: Option<Stats>,
    pub packets: Option<Stats>,
    /// What its own sensors read: its battery and its microcontroller's
    /// temperature on its own channel, 1, and any sensor of its board on
    /// the next; none if its firmware does not say.
    pub telemetry: Vec<answers::Reading>,
}

/// What an error code says, as the firmware names it.
fn error_name(code: u8) -> &'static str {
    match code {
        1 => "UNSUPPORTED_CMD",
        2 => "NOT_FOUND",
        3 => "TABLE_FULL",
        4 => "BAD_STATE",
        5 => "FILE_IO_ERROR",
        6 => "ILLEGAL_ARG",
        _ => "UNKNOWN",
    }
}

/// A refusal of one of its settings, named as the API names it: the
/// radio's reason, its error code or its console's words, is logged.
fn refused_at(what: &'static str) -> impl FnOnce(AdminError) -> AdminError {
    move |error| match error {
        AdminError::Refused(why) => {
            tracing::info!(setting = what, reason = %why, "the radio refused a setting");
            AdminError::Refused(what.to_owned())
        }
        other => other,
    }
}

/// The radio as the other nodes see it: where it listens, in words.
fn describe(local: &mut LocalNode, settings: &Settings) {
    // Frequency in kHz, bandwidth in Hz: as people write them.
    local.region = Some(format!("{:.3} MHz", f64::from(settings.frequency) / 1000.0));
    local.modem_preset = Some(format!(
        "BW {} kHz · SF{} · CR{}",
        f64::from(settings.bandwidth) / 1000.0,
        settings.spreading_factor,
        settings.coding_rate
    ));
}

/// A connection to a companion radio, which answers one command at a time:
/// what it says in answer goes to whoever asked, what it pushes on its own
/// goes to `pushes`.
pub struct Client {
    tx: mpsc::UnboundedSender<Vec<u8>>,
    answers: tokio::sync::Mutex<mpsc::UnboundedReceiver<Response>>,
    /// Holds the connection: dropping the client closes it.
    _link: Link,
    _reader: ReaderTask,
}

/// The task that reads the radio, stopped with the client.
struct ReaderTask(JoinHandle<()>);

impl Drop for ReaderTask {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Client {
    /// Connects, and returns the client with where the radio's pushes arrive.
    /// That closes when the link drops.
    pub async fn connect(
        transport: &Transport,
    ) -> io::Result<(Self, mpsc::UnboundedReceiver<Response>)> {
        let mut link = link::connect_framed(transport, Framing::Meshcore).await?;
        let (_, nothing) = mpsc::unbounded_channel();
        let mut frames = std::mem::replace(&mut link.rx, nothing);
        let (answer_tx, answers) = mpsc::unbounded_channel();
        let (push_tx, pushes) = mpsc::unbounded_channel();
        let reader = tokio::spawn(async move {
            while let Some(frame) = frames.recv().await {
                let Some(response) = Response::parse(&frame) else {
                    tracing::debug!(code = frame.first(), "unreadable frame from the radio");
                    continue;
                };
                let to = if response.is_push() {
                    &push_tx
                } else {
                    &answer_tx
                };
                if to.send(response).is_err() {
                    return;
                }
            }
        });
        Ok((
            Self {
                tx: link.tx.clone(),
                answers: tokio::sync::Mutex::new(answers),
                _link: link,
                _reader: ReaderTask(reader),
            },
            pushes,
        ))
    }

    /// Sends a command and gathers what the radio answers, up to and including
    /// the answer `done` recognises, or an error.
    pub async fn ask(
        &self,
        command: Vec<u8>,
        done: impl Fn(&Response) -> bool,
        timeout: Duration,
    ) -> Result<Vec<Response>, &'static str> {
        let mut answers = self.answers.lock().await;
        // Whatever is left over from a command given up on is not an answer
        // to this one.
        while answers.try_recv().is_ok() {}
        self.tx.send(command).map_err(|_| "the link closed")?;
        let deadline = Instant::now() + timeout;
        let mut got = Vec::new();
        loop {
            let answer = tokio::time::timeout_at(deadline, answers.recv())
                .await
                .map_err(|_| "the radio did not answer")?
                .ok_or("the link closed")?;
            let last = done(&answer) || matches!(answer, Response::Error(_));
            got.push(answer);
            if last {
                return Ok(got);
            }
        }
    }

    /// Sends a command whose answer is a single frame.
    pub async fn ask_one(
        &self,
        command: Vec<u8>,
        done: impl Fn(&Response) -> bool,
    ) -> Result<Response, &'static str> {
        self.ask(command, done, ANSWER_TIMEOUT)
            .await?
            .pop()
            .ok_or("the radio did not answer")
    }

    /// Opens a companion session, saying meshctl is what is connecting.
    pub async fn start(&self) -> Result<SelfInfo, &'static str> {
        match self
            .ask_one(command::app_start(APP_NAME), |r| {
                matches!(r, Response::SelfInfo(_))
            })
            .await?
        {
            Response::SelfInfo(me) => Ok(me),
            _ => Err("the radio refused APP_START"),
        }
    }

    /// Gives a command whose answer is `Ok`: what the radio says otherwise,
    /// as it names it.
    pub async fn done(&self, command: Vec<u8>) -> Result<(), AdminError> {
        match self.ask_one(command, |r| matches!(r, Response::Ok)).await {
            Ok(Response::Ok) => Ok(()),
            Ok(Response::Error(code)) => Err(AdminError::Refused(error_name(code).to_owned())),
            Ok(_) => Err(AdminError::Refused("UNEXPECTED".to_owned())),
            Err("the radio did not answer") => Err(AdminError::NoAnswer),
            Err(_) => Err(AdminError::NotConnected),
        }
    }

    /// Sets the radio's clock if it is behind, as it keeps no time of its
    /// own across a power cut and dates what it sends by it; not by a host's
    /// that reads wrong for sure. It cannot be set back: a clock ahead is
    /// only said. How many seconds it is ahead of the host's then, behind
    /// if negative; none if it did not say.
    pub async fn keep_time(&self) -> Option<i64> {
        let Ok(Response::CurrentTime(radio)) = self
            .ask_one(command::get_time(), |r| {
                matches!(r, Response::CurrentTime(_))
            })
            .await
        else {
            return None;
        };
        let host = now();
        if radio.saturating_add(CLOCK_SLACK) < host && host >= HOST_CLOCK_SINCE {
            match self.done(command::set_time(host)).await {
                Ok(()) => {
                    tracing::info!(behind = host - radio, "set the radio's clock");
                    return Some(0);
                }
                Err(error) => tracing::warn!(?error, "cannot set the radio's clock"),
            }
        } else if radio > host.saturating_add(CLOCK_SLACK) {
            tracing::warn!(
                ahead = radio - host,
                "the radio's clock is ahead, and cannot be set back"
            );
        }
        Some(i64::from(radio) - i64::from(host))
    }

    /// The seconds it has spent sending and receiving since it started, as
    /// its radio's figures say; none if its firmware has none.
    pub async fn airtime(&self) -> Result<Option<(u32, u32)>, AdminError> {
        Ok(match self.radio_stats().await? {
            Some(Stats::Radio {
                tx_air_secs,
                rx_air_secs,
                ..
            }) => Some((tx_air_secs, rx_air_secs)),
            _ => None,
        })
    }

    /// What its own sensors read: its battery and its microcontroller's
    /// temperature on its own channel, and any sensor of its board on the
    /// next; none if its firmware does not say.
    pub async fn own_telemetry(&self) -> Result<Vec<answers::Reading>, AdminError> {
        match self
            .ask_one(command::get_own_telemetry(), |r| {
                matches!(r, Response::Telemetry { .. })
            })
            .await
        {
            Ok(Response::Telemetry { data, .. }) => Ok(answers::telemetry(&data)),
            Ok(_) => Ok(Vec::new()),
            Err("the radio did not answer") => Err(AdminError::NoAnswer),
            Err(_) => Err(AdminError::NotConnected),
        }
    }

    /// Its radio's figures alone, as they are now: the noise it hears, the
    /// last packet's signal and its airtime; none if its firmware has none.
    pub async fn radio_stats(&self) -> Result<Option<Stats>, AdminError> {
        match self
            .ask_one(command::get_stats(1), |r| matches!(r, Response::Stats(_)))
            .await
        {
            Ok(Response::Stats(stats @ Stats::Radio { .. })) => Ok(Some(stats)),
            Ok(_) => Ok(None),
            Err("the radio did not answer") => Err(AdminError::NoAnswer),
            Err(_) => Err(AdminError::NotConnected),
        }
    }

    /// Its battery's voltage, in millivolts, alone.
    pub async fn battery(&self) -> Result<u16, AdminError> {
        match self
            .ask_one(command::get_battery(), |r| {
                matches!(r, Response::Battery { .. })
            })
            .await
        {
            Ok(Response::Battery { millivolts, .. }) => Ok(millivolts),
            Ok(_) | Err("the radio did not answer") => Err(AdminError::NoAnswer),
            Err(_) => Err(AdminError::NotConnected),
        }
    }

    /// Its battery and storage, and each kind of figure it has.
    pub async fn status(&self) -> Result<Status, AdminError> {
        let mut status = Status::default();
        match self
            .ask_one(command::get_battery(), |r| {
                matches!(r, Response::Battery { .. })
            })
            .await
        {
            Ok(Response::Battery {
                millivolts,
                used_kb,
                total_kb,
            }) => {
                status.battery_mv = Some(millivolts);
                status.storage_used_kb = used_kb;
                status.storage_total_kb = total_kb;
            }
            Ok(_) => {}
            Err("the radio did not answer") => return Err(AdminError::NoAnswer),
            Err(_) => return Err(AdminError::NotConnected),
        }
        for kind in 0..3 {
            if let Ok(Response::Stats(stats)) = self
                .ask_one(command::get_stats(kind), |r| {
                    matches!(r, Response::Stats(_))
                })
                .await
            {
                match stats {
                    Stats::Core { .. } => status.core = Some(stats),
                    Stats::Radio { .. } => status.radio = Some(stats),
                    Stats::Packets { .. } => status.packets = Some(stats),
                }
            }
        }
        status.telemetry = self.own_telemetry().await.unwrap_or_default();
        Ok(status)
    }

    /// The settings it answers each on its own: none of those its firmware
    /// does not have.
    pub async fn extras(&self) -> Extras {
        let mut extras = Extras::default();
        if let Ok(Response::Tuning {
            rx_delay,
            airtime_factor,
        }) = self
            .ask_one(command::get_tuning(), |r| {
                matches!(r, Response::Tuning { .. })
            })
            .await
        {
            extras.tuning = Some((rx_delay, airtime_factor));
        }
        if let Ok(Response::AutoAdd { config, max_hops }) = self
            .ask_one(command::get_autoadd(), |r| {
                matches!(r, Response::AutoAdd { .. })
            })
            .await
        {
            extras.autoadd = Some((config, max_hops));
        }
        if let Ok(Response::RepeatFrequencies(ranges)) = self
            .ask_one(command::get_repeat_frequencies(), |r| {
                matches!(r, Response::RepeatFrequencies(_))
            })
            .await
        {
            extras.repeat_frequencies = Some(ranges);
        }
        if let Ok(Response::DefaultScope(scope)) = self
            .ask_one(command::get_default_scope(), |r| {
                matches!(r, Response::DefaultScope(_))
            })
            .await
        {
            extras.default_scope = Some(scope);
        }
        if let Ok(Response::CustomVars(vars)) = self
            .ask_one(command::get_custom_vars(), |r| {
                matches!(r, Response::CustomVars(_))
            })
            .await
        {
            extras.gps = vars
                .iter()
                .find(|(name, _)| name == "gps")
                .map(|(_, value)| value == "1");
        }
        extras.console = self.console_settings(extras.gps.is_some()).await;
        extras
    }

    /// What its console says, `> ` and all; none if it has no console, as
    /// before firmware 14, or does not answer.
    async fn console_says(&self, command: &str) -> Option<String> {
        match self
            .ask_one(command::run_command(command), |r| {
                matches!(r, Response::CliReply(_))
            })
            .await
        {
            Ok(Response::CliReply(text)) => Some(text),
            _ => None,
        }
    }

    /// The settings only its console tells, its GPS's with a GPS: none at
    /// all without a console, and none of what it does not know.
    async fn console_settings(&self, gps: bool) -> Console {
        let Some(first) = self.console_says("get txdelay").await else {
            return Console::default();
        };
        let mut console = Console {
            tx_delay: said(&first).and_then(thousandths_said),
            ..Console::default()
        };
        console.direct_tx_delay = self
            .console_get("get direct.txdelay")
            .await
            .as_deref()
            .and_then(thousandths_said);
        console.cad = self
            .console_get("get cad")
            .await
            .as_deref()
            .and_then(switch_said);
        console.interference = self
            .console_get("get int.thresh")
            .await
            .as_deref()
            .and_then(number_said);
        console.agc_reset = self
            .console_get("get agc.reset.interval")
            .await
            .as_deref()
            .and_then(number_said);
        console.rx_gain = self
            .console_get("get radio.rxgain")
            .await
            .as_deref()
            .and_then(switch_said);
        if gps {
            console.gps_period = self
                .console_get("gps period")
                .await
                .as_deref()
                .and_then(number_said);
            console.gps_first_fix = self
                .console_get("gps firstfix")
                .await
                .as_deref()
                .and_then(number_said);
        }
        console.buzzer = self
            .console_get("get buzzer")
            .await
            .as_deref()
            .and_then(switch_said);
        console.adc_multiplier = self
            .console_get("get adc.multiplier")
            .await
            .as_deref()
            .and_then(thousandths_said);
        console.ble_name = self.console_get("get ble.name").await;
        console
    }

    /// What a console's `get` says, without its `> `; none if it says
    /// anything else.
    async fn console_get(&self, command: &str) -> Option<String> {
        let reply = self.console_says(command).await?;
        said(&reply).map(str::to_owned)
    }

    pub async fn device(&self) -> Option<DeviceInfo> {
        match self
            .ask_one(command::device_query(), |r| {
                matches!(r, Response::DeviceInfo(_))
            })
            .await
        {
            Ok(Response::DeviceInfo(device)) => Some(device),
            _ => None,
        }
    }

    /// Every contact changed since `since`, and the latest change among them.
    pub async fn contacts(&self, since: u32) -> Result<(Vec<Contact>, u32), &'static str> {
        let answers = self
            .ask(
                command::get_contacts(since),
                |r| matches!(r, Response::ContactEnd(_)),
                CONTACTS_TIMEOUT,
            )
            .await?;
        let mut latest = since;
        let mut contacts = Vec::new();
        for answer in answers {
            match answer {
                Response::Contact(contact) => contacts.push(contact),
                Response::ContactEnd(changed) => latest = latest.max(changed),
                Response::Error(_) => return Err("the radio refused its contacts"),
                _ => {}
            }
        }
        Ok((contacts, latest))
    }

    /// The channels set up in the first `slots` slots, each with its
    /// secret.
    pub async fn channels(&self, slots: u8) -> Vec<(u8, String, [u8; 16])> {
        let mut channels = Vec::new();
        for index in 0..slots {
            match self
                .ask_one(command::get_channel(index), |r| {
                    matches!(r, Response::ChannelInfo { .. })
                })
                .await
            {
                Ok(Response::ChannelInfo {
                    index,
                    name,
                    secret,
                }) if !name.is_empty() => {
                    channels.push((index, name, secret));
                }
                Ok(Response::ChannelInfo { .. }) => {}
                // Past the last slot the radio has.
                _ => break,
            }
        }
        channels
    }

    /// Each of the first `slots` slots as the radio has it now, set or
    /// empty, to the last it has: every one, or nothing if one goes
    /// unanswered, as what is changed by them must not miss any.
    pub async fn channel_slots(&self, slots: u8) -> Result<Vec<Option<SlotChannel>>, AdminError> {
        let mut read = Vec::with_capacity(usize::from(slots));
        for index in 0..slots {
            match self
                .ask_one(command::get_channel(index), |r| {
                    matches!(r, Response::ChannelInfo { .. })
                })
                .await
            {
                Ok(Response::ChannelInfo {
                    index: told,
                    name,
                    secret,
                }) if told == index => read.push((!name.is_empty()).then_some((name, secret))),
                // Past the last slot the radio has.
                Ok(Response::Error(_)) => break,
                Ok(_) => return Err(AdminError::Refused("UNEXPECTED".to_owned())),
                Err("the radio did not answer") => return Err(AdminError::NoAnswer),
                Err(_) => return Err(AdminError::NotConnected),
            }
        }
        Ok(read)
    }

    /// The next message queued, if any.
    pub async fn next_message(&self) -> Result<Option<Response>, &'static str> {
        let answer = self
            .ask_one(command::sync_next_message(), |r| {
                matches!(
                    r,
                    Response::ContactMessage(_)
                        | Response::ChannelMessage(_)
                        | Response::NoMoreMessages
                )
            })
            .await?;
        Ok(match answer {
            Response::NoMoreMessages | Response::Error(_) => None,
            message => Some(message),
        })
    }
}

/// The node number a public key stands for.
fn num_of(key: &[u8]) -> u32 {
    let mut first = [0u8; 4];
    first.copy_from_slice(&key[..4]);
    u32::from_be_bytes(first)
}

/// What a contact type is called, as roles are elsewhere.
fn role_name(kind: u8) -> String {
    match kind {
        1 => "CHAT".to_owned(),
        2 => "REPEATER".to_owned(),
        3 => "ROOM".to_owned(),
        4 => "SENSOR".to_owned(),
        // None of those, as a node that gives the firmware's none (0) or one
        // still to come: not known, rather than a bare number.
        _ => "UNKNOWN".to_owned(),
    }
}

/// A contact's kind, from the role [`role_name`] names: a chat's if it is
/// none of the others.
fn kind_of(role: &str) -> u8 {
    match role {
        "REPEATER" => 2,
        "ROOM" => 3,
        "SENSOR" => 4,
        _ => 1,
    }
}

/// A position as MeshCore gives it, in millionths of a degree; none at zero.
/// Under this, in millivolts, a radio has no battery it can measure, or
/// none: what it says is no voltage of one.
const MIN_BATTERY_MV: u16 = 2_000;

/// What battery a MeshCore radio has, to tell how full it is from its
/// voltage.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Chemistry {
    /// Li-ion or LiPo.
    #[default]
    Lithium,
    /// LiFePO4.
    Lifepo4,
}

impl Chemistry {
    /// A resting cell's voltage, in millivolts, full to empty by tenths, as
    /// Meshtastic's firmware has it (Power.h, OCV_ARRAY).
    fn resting(self) -> [u16; 11] {
        match self {
            Self::Lithium => [
                4190, 4050, 3990, 3890, 3800, 3720, 3630, 3530, 3420, 3300, 3100,
            ],
            Self::Lifepo4 => [
                3650, 3400, 3340, 3320, 3300, 3280, 3270, 3260, 3240, 3200, 2500,
            ],
        }
    }
}

/// How full a MeshCore radio's battery is, in percent, from its voltage, as
/// Meshtastic's firmware works it out: between the two tenths of its
/// chemistry's table it falls in. More than 100 over its full cell's, as
/// a Meshtastic radio says it is on power, as the firmware takes it to be
/// charging: a radio on USB reads so, which a battery just charged also does
/// a while. None when it has no battery it can measure.
pub fn battery_level(millivolts: u16, chemistry: Chemistry) -> Option<u32> {
    if millivolts < MIN_BATTERY_MV {
        return None;
    }
    let resting = chemistry.resting();
    if millivolts >= resting[0] + 10 {
        return Some(101);
    }
    let Some(i) = resting.iter().position(|&at| at <= millivolts) else {
        return Some(0);
    };
    if i == 0 {
        return Some(100);
    }
    // Between the tenth below and the one above, in a straight line.
    let (low, high) = (u32::from(resting[i]), u32::from(resting[i - 1]));
    let tenths = (10 - i as u32) * 1000 + (u32::from(millivolts) - low) * 1000 / (high - low);
    Some((tenths + 50) / 100)
}

fn position(lat: i32, lon: i32) -> Option<Position> {
    (lat != 0 || lon != 0).then(|| Position {
        latitude: f64::from(lat) / 1e6,
        longitude: f64::from(lon) / 1e6,
        altitude: None,
        radius: None,
        source: None,
    })
}

/// When the radio last heard of a contact. Not the time in its advert, which
/// is the sender's clock and may be anything (adverts from next year are
/// common), but when the radio itself last updated the contact, by its own
/// clock; never later than now.
fn last_heard(contact: &Contact) -> Option<u32> {
    let heard = match contact.last_modified {
        0 => contact.last_advert,
        updated => updated,
    };
    (heard > 0).then(|| heard.min(now()))
}

/// A contact taken for its node, in place of what was known of it, but for
/// what meshctl alone knows: how far its adverts are heard from, and whether
/// it is ignored. As kept.
fn put_contact(state: &mut MeshState, mut node: Node) -> Node {
    if let Some(known) = state.nodes.get(&node.num) {
        node.advert_hops = node.advert_hops.or(known.advert_hops);
        node.ignored = known.ignored;
    }
    state.nodes.insert(node.num, node.clone());
    node
}

/// An advert heard through so many hops: its sender heard that far, the
/// fewest of the copies of the same advert, told as its node changes. Not
/// a way to it, which the radio learns otherwise.
fn advert_heard(mesh: &Mesh, session: &Session, num: u32, timestamp: u32, hops: u32) {
    let fewest = {
        let mut adverts = session.adverts.lock().unwrap_or_else(|e| e.into_inner());
        let fewest = match adverts.get(&num) {
            Some(&(at, before)) if at == timestamp => before.min(hops),
            _ => hops,
        };
        adverts.insert(num, (timestamp, fewest));
        fewest
    };
    mesh.update(|state| match state.nodes.get_mut(&num) {
        Some(node) if node.advert_hops != Some(fewest) => {
            node.advert_hops = Some(fewest);
            vec![Event::Node(node.clone())]
        }
        _ => Vec::new(),
    });
}

fn node_from(contact: &Contact) -> Node {
    Node {
        num: num_of(&contact.public_key),
        user: Some(User {
            long_name: contact.name.clone(),
            short_name: String::new(),
            hw_model: String::new(),
            role: role_name(contact.kind),
            public_key: contact.public_key.to_vec(),
            licensed: false,
            unmessagable: false,
        }),
        position: position(contact.lat, contact.lon),
        last_heard: last_heard(contact),
        snr: None,
        rssi: None,
        hops_away: hops(contact.path_len.cast_unsigned()),
        advert_hops: None,
        route: route_of(contact.path_len.cast_unsigned(), &contact.path),
        via_mqtt: false,
        favorite: contact.flags & 1 != 0,
        // Kept by meshctl alone, see `put_contact`.
        ignored: false,
        muted: false,
        battery_level: None,
        voltage: None,
        channel_utilization: None,
        // A contact is what the radio keeps.
        on_radio: Some(true),
        status: None,
        status_at: None,
    }
}

/// Splits the `NAME: message` a MeshCore client writes, at the first
/// colon-space: whatever the person typed comes after it. A name too long or
/// spanning lines was punctuation, not a name, and the text is left whole.
fn split_sender(text: &str) -> Option<(&str, &str)> {
    let (name, body) = text.split_once(": ")?;
    if name.is_empty() || body.is_empty() || name.chars().count() > 32 || name.contains('\n') {
        return None;
    }
    Some((name, body))
}

/// An id for a message that has none of its own, so that the same message
/// heard twice (replayed on reconnecting, say) is known to be the same.
fn message_id(from: &[u8], timestamp: u32, text: &str) -> u32 {
    let mut hasher = DefaultHasher::new();
    from.hash(&mut hasher);
    timestamp.hash(&mut hasher);
    text.hash(&mut hasher);
    // The low half of the hash; zero is kept for "none".
    (u32::try_from(hasher.finish() & 0xffff_ffff).unwrap_or(1)).max(1)
}

/// How many hops a path has, from the byte the radio describes it with: the
/// low six bits count the hops, the top two say how many bytes each hop's
/// hash takes (on firmware that lets it be more than one). All ones is no
/// path known.
fn hops(path_len: u8) -> Option<u32> {
    (path_len != NO_PATH).then_some(u32::from(path_len & 0x3f))
}

/// The radio's own name, as it writes it before what it says on a channel.
fn own_name(mesh: &Mesh) -> String {
    mesh.read(|state| {
        let me = state.local.as_ref()?.num;
        Some(state.nodes.get(&me)?.user.as_ref()?.long_name.clone())
    })
    .unwrap_or_default()
}

/// A contact's path out: its length byte, and its hashes.
type Path = (u8, Vec<u8>);

/// The route a contact's path is, if the radio knows one.
fn route_of(path_len: u8, path: &[u8]) -> Option<ContactPath> {
    (path_len != NO_PATH).then(|| {
        let hash_size = (path_len >> 6) + 1;
        let bytes = usize::from(path_len & 0x3f) * usize::from(hash_size);
        ContactPath {
            hash_size,
            path: path[..bytes.min(path.len())].to_vec(),
        }
    })
}

/// The byte a route's length is told with, as the firmware reads it: the
/// size of each hop's hash, less one, in the top two bits, and how many
/// hops in the rest. None if it cannot be one: hashes of 1 to 3 bytes, and
/// no more than the 64 bytes a path holds.
pub(crate) fn route_len(route: &ContactPath) -> Option<u8> {
    let size = usize::from(route.hash_size);
    if !(1..=3).contains(&size) || !route.path.len().is_multiple_of(size) || route.path.len() > 64 {
        return None;
    }
    let hops = u8::try_from(route.path.len() / size).ok()?;
    Some(((route.hash_size - 1) << 6) | hops)
}

/// A request waiting for its answer: who it went to, and what it asked.
/// What was asked of a node, by the tag it went by: of whom, what, and
/// where to say it was answered, which frees the radio for the next.
struct Asked {
    from: u32,
    what: Asking,
    answered: Option<tokio::sync::oneshot::Sender<()>>,
}

/// A trace sent: to whom, when, and for a traceroute the hops it goes
/// along, by their hashes; none for a ping.
type Pinged = (u32, std::time::Instant, Option<Vec<Vec<u8>>>);

/// What a request asks: anonymously, or of a node logged in to, as the
/// firmware numbers each; the way to a node and back; or what a sensor kept
/// over so many seconds back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asking {
    Anonymous(u8),
    LoggedIn(u8),
    Route,
    Series(u32),
}

/// A try of a direct message, waiting for its acknowledgement.
#[derive(Debug, Clone, Copy)]
struct Pending {
    /// Who it went to.
    to: u32,
    /// The tag of the message's first try: the id it is known by.
    id: [u8; 4],
}

/// How many times a direct message goes along the path the radio keeps to
/// its contact, and then flooded, the path forgotten, before it is given up
/// on: as MeshCore's own app tries with a path, the flood's
/// acknowledgement bringing the radio a new one.
const DIRECT_TRIES: u8 = 3;
const FLOOD_TRIES: u8 = 2;

/// The open session with a radio: what sending needs.
#[derive(Clone)]
pub(crate) struct Session {
    client: Arc<Client>,
    /// Every contact's whole public key, by the node number it stands for.
    keys: Arc<Mutex<HashMap<u32, [u8; 32]>>>,
    /// Direct messages waiting for their acknowledgement: the tag the radio
    /// gave each try, and the message it is a try of.
    pending: Arc<Mutex<HashMap<[u8; 4], Pending>>>,
    /// Every contact's path out, its length byte and its hashes, by its node
    /// number.
    paths: Arc<Mutex<HashMap<u32, Path>>>,
    /// Requests waiting for their answer: the tag the radio gave, who they
    /// went to and what they asked.
    asked: Arc<Mutex<HashMap<[u8; 4], Asked>>>,
    /// Held while the radio waits for an answer to a request or a login:
    /// it waits for one at a time, and another would make it forget it.
    waiting: Arc<tokio::sync::Mutex<()>>,
    /// Pings waiting for their trace back, by its tag: to whom, and when.
    pinged: Arc<Mutex<HashMap<[u8; 4], Pinged>>>,
    /// Held while a message is sent with a region of its own, set before it
    /// and back after: another is not sent in between.
    sending: Arc<tokio::sync::Mutex<()>>,
    /// Held while the channels are changed, from reading them to reading
    /// them back: another change, read from before this one is written,
    /// would put back what it moved and leave a channel in two slots.
    channels: Arc<tokio::sync::Mutex<()>>,
    /// Held while the radio's own settings are changed, from reading them to
    /// reading them back: some go to it together, its other parameters, and
    /// another change, read from before this one is written, would put back
    /// what this one changed.
    settings: Arc<tokio::sync::Mutex<()>>,
    /// The packets heard lately, to tell which message each copy is.
    heard: Arc<Mutex<Heard>>,
    /// Each node's latest advert heard, by the time in it, and the fewest
    /// hops a copy of it came through.
    adverts: Arc<Mutex<HashMap<u32, (u32, u32)>>>,
    /// Logins waiting for their answer, by the first six bytes of the key of
    /// the node they went to: what it let in as, or none if it refused.
    logins: Arc<Mutex<HashMap<[u8; 6], LoginWait>>>,
    /// The tags nodes send their telemetry by, of their own accord, as each
    /// was asked to: by tag, the node.
    pushes: Arc<Mutex<HashMap<[u8; 4], u32>>>,
    /// Commands sent to nodes' consoles waiting for their answers, by the
    /// node and the prefix each went with, which the node says back.
    remote: Arc<Mutex<RemoteWaits>>,
    /// Held while a command to a node's console waits for its answer: one
    /// at a time, not to crowd the mesh, nor have answers cross.
    remote_turn: Arc<tokio::sync::Mutex<()>>,
    /// The last prefix a command to a node's console went with.
    remote_tag: Arc<Mutex<u16>>,
    /// The discoveries sent lately, by their tags, and when: answers to
    /// others', heard as well, are not ours.
    discoveries: Arc<Mutex<HashMap<u32, Instant>>>,
    /// Those that answered a discovery, by node number: their whole key and
    /// their kind, to be added though never heard advertising.
    found: Arc<Mutex<HashMap<u32, Found>>>,
    /// The paths back to the radio heard lately, as a node answers what
    /// was flooded to it: a login among them.
    path_returns: Arc<Mutex<VecDeque<PathReturn>>>,
}

/// A path back to the radio, heard: from whom, by the first byte of its
/// key; which packet, its copies alike; the way it came; and when.
#[derive(Debug, Clone)]
struct PathReturn {
    from: u8,
    key: u64,
    path_len: u8,
    path: Vec<u8>,
    heard: Instant,
}

/// How long a path back heard is kept: longer than a login is waited for.
const PATH_RETURN_KEPT: Duration = Duration::from_secs(120);

/// A node that answered a discovery: its whole key and its kind.
type Found = ([u8; 32], u8);

/// The commands to nodes' consoles waiting for their answers, by node and
/// prefix.
type RemoteWaits = HashMap<(u32, [u8; 2]), RemoteWait>;

/// Where the answer of a node's console to a command is told.
type RemoteWait = tokio::sync::oneshot::Sender<String>;

/// The least a command to a node's console waits for its answer, and the
/// most: flooded far off, a while.
const REMOTE_WAIT: Duration = Duration::from_secs(10);
const REMOTE_WAIT_MOST: Duration = Duration::from_secs(45);

/// How long answers to a discovery are taken, as a repeater takes them to
/// its own: they come late, each at a random wait, on a slow radio long.
const DISCOVERY_HEARD: Duration = Duration::from_secs(60);

/// A prefix for a command to a node's console, which it says back before
/// its answer: two characters of 36, taken in turn.
fn remote_tag(last: &mut u16) -> [u8; 2] {
    const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    *last = (*last + 1) % (36 * 36);
    [
        DIGITS[usize::from(*last / 36)],
        DIGITS[usize::from(*last % 36)],
    ]
}

/// An answer of a node's console split into the prefix it says back, and
/// the rest; none if it says none.
fn prefixed(text: &str) -> Option<([u8; 2], &str)> {
    let bytes = text.as_bytes();
    (bytes.len() >= 3 && bytes[2] == b'|' && bytes[..2].iter().all(u8::is_ascii_alphanumeric))
        .then(|| ([bytes[0], bytes[1]], &text[3..]))
}

/// Where a login's answer is told: what the node let in as, or none.
type LoginWait = tokio::sync::oneshot::Sender<Option<Access>>;

/// How long a packet heard is remembered, for its later copies.
const HEARD_KEPT: Duration = Duration::from_secs(600);
/// The least a login waits for its answer, whatever the radio expects: twice
/// that is waited for, which already covers a node far off, flooded to.
const LOGIN_WAIT: Duration = Duration::from_secs(5);
/// How long a direct text heard waits for the message it is.
const DIRECT_WAIT: Duration = Duration::from_secs(30);

/// The packets a radio heard lately: those known, by what they carry, and
/// the message each is; the direct texts to it that wait for their message;
/// and the direct messages come before any copy of them, by their sender's
/// hash, that wait for theirs.
#[derive(Default)]
struct Heard {
    known: HashMap<u64, (u32, Instant)>,
    waiting: std::collections::VecDeque<HeardCopy>,
    unheard: std::collections::VecDeque<(u8, u32, Instant)>,
}

/// A copy of a packet heard, as the radio logged it.
#[derive(Clone)]
struct HeardCopy {
    packet: raw::RawPacket,
    snr: f32,
    rssi: i8,
    at: u32,
    heard: Instant,
}

impl HeardCopy {
    fn route(&self, packet_id: u32) -> crate::mesh::Route {
        crate::mesh::Route {
            packet_id,
            packet_key: self.packet.key(),
            hops: self.packet.hops(),
            flooded: self.packet.flooded(),
            snr: self.snr,
            rssi: i32::from(self.rssi),
            at: self.at,
            region: self.packet.transport.map(|codes| crate::mesh::RegionCode {
                code: codes[0],
                payload_type: self.packet.payload_type,
                payload: self.packet.payload.clone(),
            }),
        }
    }
}

/// A packet the radio heard, raw: told as the message it is a copy of, if
/// that can be said now; a direct text to it waits for its message.
/// A copy of a packet heard raw, read as far as the radio's channels and
/// contacts let: for the live view.
fn raw_heard(
    state: &MeshState,
    packet: &raw::RawPacket,
    snr: f32,
    rssi: i8,
) -> crate::mesh::RawHeard {
    use crate::mesh::RawInfo;
    let payload = &packet.payload;
    let info = match packet.payload_type {
        raw::PAYLOAD_ADVERT => {
            raw::advert(payload).map_or(RawInfo::Other, |advert| RawInfo::Advert {
                node: num_of(&advert.key),
                kind: advert.kind,
                name: advert.name,
                position: advert.position,
                timestamp: advert.timestamp,
            })
        }
        raw::PAYLOAD_GRP_TXT => {
            let opened = state.meshcore_channels.as_ref().and_then(|channels| {
                channels.secrets.iter().find_map(|(index, secret)| {
                    raw::open_channel_text(secret, payload).map(|(at, text)| (*index, at, text))
                })
            });
            match opened {
                Some((channel, timestamp, text)) => {
                    let (sender, text) = match split_sender(&text) {
                        Some((name, body)) => (Some(name.to_owned()), body.to_owned()),
                        None => (None, text),
                    };
                    RawInfo::ChannelText {
                        channel,
                        sender,
                        text,
                        timestamp,
                    }
                }
                None => RawInfo::Sealed {
                    channel_hash: payload.first().copied().unwrap_or(0),
                },
            }
        }
        // Between two nodes: whom to and from, by a byte of each one's key.
        0x00 | 0x01 | raw::PAYLOAD_TXT_MSG | 0x08 => match (payload.first(), payload.get(1)) {
            (Some(&to), Some(&from)) => RawInfo::Between { to, from },
            _ => RawInfo::Other,
        },
        raw::PAYLOAD_ANON_REQ => match (payload.first(), payload.get(1..33)) {
            (Some(&to), Some(key)) => RawInfo::Anonymous {
                to,
                from: num_of(key),
            },
            _ => RawInfo::Other,
        },
        raw::PAYLOAD_ACK => {
            payload
                .get(..4)
                .and_then(|b| b.try_into().ok())
                .map_or(RawInfo::Other, |b| RawInfo::Ack {
                    code: u32::from_le_bytes(b),
                })
        }
        // Its tag, a code, its flags, whose lowest two bits tell the size of
        // each hash of the path after them: 1, 2, 4 or 8 bytes.
        raw::PAYLOAD_TRACE => match (payload.get(..4), payload.get(8)) {
            (Some(tag), Some(flags)) => RawInfo::Trace {
                tag: u32::from_le_bytes(tag.try_into().unwrap_or_default()),
                hashes: payload.get(9..).unwrap_or_default().to_vec(),
                hash_size: 1 << (flags & 0x03),
            },
            _ => RawInfo::Other,
        },
        _ => RawInfo::Other,
    };
    crate::mesh::RawHeard {
        key: packet.key(),
        payload_type: packet.payload_type,
        route: packet.route,
        region: packet.transport.map(|codes| crate::mesh::RegionCode {
            code: codes[0],
            payload_type: packet.payload_type,
            payload: packet.payload.clone(),
        }),
        path: packet.path.clone(),
        hash_size: (packet.path_len >> 6) + 1,
        payload_len: payload.len(),
        snr,
        rssi: i32::from(rssi),
        at: now(),
        info,
    }
}

fn heard_raw(mesh: &Mesh, session: &Session, snr: f32, rssi: i8, bytes: &[u8]) {
    let Some(packet) = raw::RawPacket::parse(bytes) else {
        return;
    };
    // For the live view, every copy, read as far as it can be.
    mesh.update(|state| vec![Event::RawHeard(raw_heard(state, &packet, snr, rssi))]);
    let now = Instant::now();
    let copy = HeardCopy {
        packet,
        snr,
        rssi,
        at: crate::meshcore::now(),
        heard: now,
    };
    // An advert: how far its sender is heard from.
    if copy.packet.payload_type == raw::PAYLOAD_ADVERT
        && let Some(advert) = raw::advert(&copy.packet.payload)
        && let Some(hops) = hops(copy.packet.path_len)
    {
        advert_heard(mesh, session, num_of(&advert.key), advert.timestamp, hops);
    }
    let key = copy.packet.key();
    // A path back to the radio, flooded: the way a node's answer came.
    if copy.packet.payload_type == raw::PAYLOAD_PATH && copy.packet.flooded() {
        let own = mesh.read(|state| state.local.as_ref().map(|l| l.num.to_be_bytes()[0]));
        if let ([to, from, ..], Some(own)) = (copy.packet.payload.as_slice(), own)
            && *to == own
        {
            let mut returns = session
                .path_returns
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            returns.retain(|r| now.duration_since(r.heard) < PATH_RETURN_KEPT);
            returns.push_back(PathReturn {
                from: *from,
                key,
                path_len: copy.packet.path_len,
                path: copy.packet.path.clone(),
                heard: now,
            });
        }
    }
    let mut heard = session.heard.lock().unwrap_or_else(|e| e.into_inner());
    heard
        .known
        .retain(|_, (_, at)| now.duration_since(*at) < HEARD_KEPT);
    heard
        .waiting
        .retain(|c| now.duration_since(c.heard) < DIRECT_WAIT);
    heard
        .unheard
        .retain(|(_, _, at)| now.duration_since(*at) < DIRECT_WAIT);
    let known = heard.known.get(&key).map(|(id, _)| *id);
    let packet_id = match (known, copy.packet.payload_type) {
        (Some(id), _) => Some(id),
        (None, raw::PAYLOAD_GRP_TXT) => {
            let id = mesh.read(|state| channel_packet_id(state, &copy.packet.payload));
            if let Some(id) = id {
                heard.known.insert(key, (id, now));
            }
            id
        }
        (None, raw::PAYLOAD_TXT_MSG) => {
            // To the radio: kept for the message from its sender.
            let own = mesh.read(|state| state.local.as_ref().map(|l| l.num.to_be_bytes()[0]));
            if copy.packet.payload.first().copied() != own {
                None
            } else {
                // Its message come already, from its sender: it is that one.
                let from = copy.packet.payload.get(1).copied();
                match heard.unheard.iter().position(|(f, _, _)| Some(*f) == from) {
                    Some(at) => {
                        let id = heard.unheard.remove(at).map_or(0, |(_, id, _)| id);
                        heard.known.insert(key, (id, now));
                        Some(id)
                    }
                    None => {
                        heard.waiting.push_back(copy.clone());
                        None
                    }
                }
            }
        }
        _ => None,
    };
    drop(heard);
    if let Some(id) = packet_id {
        mesh.update(|_| vec![Event::Route(copy.route(id))]);
    }
}

/// The message a channel text heard raw is, opened with the secret of a
/// channel the radio has: as heard, or ours, as repeaters repeat it.
fn channel_packet_id(state: &MeshState, payload: &[u8]) -> Option<u32> {
    let channels = state.meshcore_channels.as_ref()?;
    let (index, timestamp, text) = channels.secrets.iter().find_map(|(index, secret)| {
        raw::open_channel_text(secret, payload).map(|(at, text)| (*index, at, text))
    })?;
    let own = state.meshcore.as_ref().map(|s| format!("{}: ", s.name));
    let me = state.local.as_ref().map(|l| l.num);
    match (own, me) {
        (Some(own), Some(me)) if text.starts_with(&own) => {
            Some(message_id(&me.to_be_bytes(), timestamp, &text[own.len()..]))
        }
        _ => Some(message_id(
            &[u8::try_from(index).unwrap_or(0)],
            timestamp,
            &text,
        )),
    }
}

/// A direct message come: the copies of it heard raw, from its sender, are
/// told as it, and so will later ones be.
fn matched_direct(mesh: &Mesh, session: &Session, from: u8, packet_id: u32) {
    let mut heard = session.heard.lock().unwrap_or_else(|e| e.into_inner());
    // The latest from its sender, and every copy of the same.
    let Some(key) = heard
        .waiting
        .iter()
        .rev()
        .find(|c| c.packet.payload.get(1).copied() == Some(from))
        .map(|c| c.packet.key())
    else {
        // Its copy may come yet, logged ahead of it but read after.
        heard.unheard.push_back((from, packet_id, Instant::now()));
        return;
    };
    let copies: Vec<HeardCopy> = heard
        .waiting
        .iter()
        .filter(|c| c.packet.key() == key)
        .cloned()
        .collect();
    heard.waiting.retain(|c| c.packet.key() != key);
    heard.known.insert(key, (packet_id, Instant::now()));
    drop(heard);
    mesh.update(|_| {
        copies
            .iter()
            .map(|c| Event::Route(c.route(packet_id)))
            .collect()
    });
}

/// What a request asks a node logged in to, as the firmware numbers it.
pub mod request {
    /// How it is doing, a repeater or a room: guests may ask.
    pub const STATUS: u8 = 0x01;
    /// What its sensors read; a guest, only its own.
    pub const TELEMETRY: u8 = 0x03;
    /// What a sensor kept of its readings over a time: the lowest, the
    /// highest and the mean of each. One logged in to read, at least.
    pub const SERIES: u8 = 0x04;
    /// Who may log in to it, and as what: only its admin may ask.
    pub const ACCESS_LIST: u8 = 0x05;
    /// The nodes it hears straight.
    pub const NEIGHBOURS: u8 = 0x06;
    /// Its firmware, its name and its owner.
    pub const OWNER: u8 = 0x07;
    /// That it send its telemetry of its own accord, as long as asked, each
    /// time a reading watched moves further than asked: a repeater or a
    /// sensor from firmware 1.19, logged in to read at least, and with a
    /// region to send it in.
    pub const SUBSCRIBE: u8 = 0x08;
    /// That it stop sending it.
    pub const UNSUBSCRIBE: u8 = 0x09;
}

/// What of a companion's telemetry a contact may ask for, as the firmware's
/// `TELEM_PERM_*` bits: its battery, where it is, its sensors.
pub const TELEMETRY_BASE: u8 = 0x01;
pub const TELEMETRY_LOCATION: u8 = 0x02;
pub const TELEMETRY_ENVIRONMENT: u8 = 0x04;
/// That it may run commands on the radio's console from the mesh, as the
/// firmware's remote CLI bit, from 1.19 on: kept above the telemetry's.
pub const REMOTE_CLI: u8 = 0x08;
const TELEMETRY_ALL: u8 = TELEMETRY_BASE | TELEMETRY_LOCATION | TELEMETRY_ENVIRONMENT | REMOTE_CLI;

/// What a contact may ask for, as its flags keep it: above the favourite's.
fn access_of(flags: u8) -> u8 {
    flags >> 1 & TELEMETRY_ALL
}

/// A contact's flags letting it ask for what is said, and no more: the
/// favourite's bit, and any above these, as they were.
fn with_access(flags: u8, access: u8) -> u8 {
    (flags & !(TELEMETRY_ALL << 1)) | (access & TELEMETRY_ALL) << 1
}

/// The longest a node keeps sending its telemetry, asked once: firmware's
/// `TELEM_SUBSCRIBE_MAX_SECS`.
pub const SUBSCRIBE_MAX_SECONDS: u16 = 3600;

/// How far the readings watched have to move for a node to send its
/// telemetry again: its own battery's voltage, in volts, and its
/// temperature, in degrees Celsius; none, not watched.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Watched {
    pub voltage: Option<f32>,
    pub temperature: Option<f32>,
}

impl Watched {
    /// As the firmware takes it, in Cayenne LPP: on the node's own channel,
    /// each its type and how far, as the type is told. Empty when nothing is
    /// watched, which the firmware does not take.
    pub fn lpp(&self) -> Vec<u8> {
        let mut data = Vec::new();
        if let Some(volts) = self.voltage {
            // Hundredths of a volt, unsigned.
            let hundredths = (volts.max(0.0) * 100.0).round().min(f32::from(u16::MAX));
            data.extend([1, 116]);
            data.extend(lpp_u16(hundredths).to_be_bytes());
        }
        if let Some(degrees) = self.temperature {
            // Tenths of a degree, signed, and a distance never below none.
            let tenths = (degrees.max(0.0) * 10.0).round().min(f32::from(i16::MAX));
            data.extend([1, 103]);
            data.extend(lpp_u16(tenths).to_be_bytes());
        }
        data
    }
}

/// A value already rounded and within two bytes, as those bytes.
fn lpp_u16(value: f32) -> u16 {
    // Rounded and clamped by the caller: within range.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let value = value as u16;
    value
}

/// How many neighbours are asked for at once: as many as an answer holds,
/// each in nine bytes.
const NEIGHBOURS_ASKED: u8 = 14;

/// The least a request waits for its answer before the radio is let ask
/// another.
const ASK_WAIT: Duration = Duration::from_secs(5);

/// The least a ping waits for its trace back before it is given up on: one
/// heard straight comes back in a second or two.
const PING_WAIT: Duration = Duration::from_secs(5);

/// The most hashes a trace goes along, there and back: one less than the
/// firmware's 64, as each hop leaves its SNR in the packet's path, which
/// takes no more than 63.
pub const TRACE_HOPS: usize = 63;

/// A route given to trace along: the repeaters to the node, in order from
/// the radio out, each by the start of its key, of `width` bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TracePath {
    pub width: u8,
    pub relays: Vec<Vec<u8>>,
}

/// A ping's tag: of whom and when, as a trace goes by one of its own.
fn ping_tag(num: u32) -> u32 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    num.rotate_left(7) ^ nanos
}

/// What an anonymous request asks a node for, as the firmware numbers it.
pub mod anonymous {
    /// The regions it repeats on.
    pub const REGIONS: u8 = 0x01;
    /// Its name and what its owner says, with no firmware: of one heard
    /// straight, or on a path known, with no login.
    pub const OWNER: u8 = 0x02;
}

/// What a node answered a request with, read by what was asked: an
/// anonymous answer starts with its clock; one logged in to, with nothing
/// before. A room's status is a room's.
fn answer_of(asked: Asking, data: &[u8], room: bool) -> Option<crate::mesh::Answer> {
    use crate::mesh::Answer;
    let asked = match asked {
        Asking::LoggedIn(request::STATUS) => {
            return answers::status(data, room).map(Answer::Status);
        }
        Asking::LoggedIn(request::TELEMETRY) => {
            return Some(Answer::Telemetry(answers::telemetry(data)));
        }
        Asking::LoggedIn(request::NEIGHBOURS) => {
            let (total, heard) = answers::neighbours(data, 4)?;
            let heard = heard
                .into_iter()
                .map(|n| crate::mesh::Neighbour {
                    node: num_of(&n.prefix),
                    seconds_ago: n.seconds_ago,
                    snr: n.snr,
                })
                .collect();
            return Some(Answer::Neighbours { total, heard });
        }
        Asking::LoggedIn(request::OWNER) => return answers::owner(data).map(Answer::Owner),
        // For how long it took it, and the region it sends in: none, not
        // taken, as with no region to send in.
        Asking::LoggedIn(request::SUBSCRIBE) => {
            let seconds = u16::from_le_bytes([*data.first()?, *data.get(1)?]);
            let scope = data
                .get(4..)
                .map(|name| {
                    let name = name.split(|b| *b == 0).next().unwrap_or_default();
                    String::from_utf8_lossy(name).into_owned()
                })
                .unwrap_or_default();
            return Some(Answer::Subscribed { seconds, scope });
        }
        Asking::LoggedIn(request::UNSUBSCRIBE) => return Some(Answer::Unsubscribed),
        // Each one by the first six bytes of its key, and its bits.
        Asking::LoggedIn(request::ACCESS_LIST) => {
            let listed = data
                .as_chunks::<7>()
                .0
                .iter()
                .map(|entry| {
                    let mut start = [0; 6];
                    start.copy_from_slice(&entry[..6]);
                    (num_of(&start), start, entry[6])
                })
                .collect();
            return Some(Answer::AccessList(listed));
        }
        Asking::Series(seconds) => {
            let (clock, readings) = answers::series(data)?;
            return Some(Answer::Series {
                seconds,
                clock,
                readings,
            });
        }
        // Its answer comes as no binary one.
        Asking::LoggedIn(_) | Asking::Route => return None,
        Asking::Anonymous(kind) => kind,
    };
    let clock = data
        .get(..4)
        .and_then(|b| b.try_into().ok())
        .map(u32::from_le_bytes);
    match asked {
        // Its name and its owner's words, after its clock: no firmware.
        anonymous::OWNER => {
            let said = answers::owner(&[b"\n", data.get(4..)?].concat())?;
            Some(crate::mesh::Answer::Owner(said))
        }
        anonymous::REGIONS => {
            let text = String::from_utf8_lossy(data.get(4..).unwrap_or_default()).into_owned();
            let mut unscoped = false;
            let mut names = Vec::new();
            for name in text.trim_end_matches('\0').split(',') {
                let name = name.trim_matches(|c: char| c == '\0' || c.is_whitespace());
                match name {
                    "" => {}
                    "*" => unscoped = true,
                    name => names.push(name.trim_start_matches('#').to_owned()),
                }
            }
            Some(crate::mesh::Answer::Regions {
                names,
                unscoped,
                clock,
            })
        }
        _ => None,
    }
}

impl Session {
    pub(crate) async fn send_text(
        &self,
        mesh: &Mesh,
        outgoing: &OutgoingText,
    ) -> Result<Sent, SendError> {
        self.scoped(outgoing.scope, self.send_now(mesh, outgoing))
            .await
    }

    /// Something sent, one thing at a time, in a region of its own if given:
    /// set just before, and back just after, sent or not.
    async fn scoped<T>(
        &self,
        scope: Option<crate::mesh::Scope>,
        send: impl std::future::Future<Output = Result<T, SendError>>,
    ) -> Result<T, SendError> {
        let _sending = self.sending.lock().await;
        if let Some(scope) = scope {
            let set = match scope {
                crate::mesh::Scope::Region(key) => command::set_flood_scope(Some(&key)),
                crate::mesh::Scope::Unscoped => command::set_flood_unscoped(),
            };
            self.client
                .done(set)
                .await
                .map_err(|_| SendError::Refused)?;
        }
        let sent = send.await;
        if scope.is_some()
            && let Err(error) = self.client.done(command::set_flood_scope(None)).await
        {
            tracing::warn!(?error, "the radio's region not set back");
        }
        sent
    }

    /// A try of a direct message: the tag its acknowledgement will carry,
    /// how long the radio reckons it takes to come, and whether it was
    /// flooded.
    async fn try_text(
        &self,
        prefix: &[u8; 6],
        stamp: u32,
        attempt: u8,
        text: &str,
    ) -> Result<([u8; 4], Duration, bool), SendError> {
        let answer = self
            .client
            .ask_one(command::send_text(prefix, stamp, attempt, text), |r| {
                matches!(r, Response::MessageSent { .. })
            })
            .await
            .map_err(|_| SendError::NotConnected)?;
        let Response::MessageSent {
            tag,
            timeout_ms,
            flood,
        } = answer
        else {
            return Err(SendError::Refused);
        };
        Ok((tag, Duration::from_millis(u64::from(timeout_ms)), flood))
    }

    /// Whether any try of a direct message still waits for its
    /// acknowledgement: none, once one came.
    fn awaiting(&self, id: [u8; 4]) -> bool {
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .any(|p| p.id == id)
    }

    /// Has the radio forget its path to a contact: what goes to it floods
    /// next, and finds another.
    async fn forget_path(&self, mesh: &Mesh, num: u32, key: &[u8; 32]) -> Result<(), AdminError> {
        forgotten(self.client.done(command::reset_path(key)).await)?;
        self.paths
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(num, (NO_PATH, Vec::new()));
        mesh.update(|state| match state.nodes.get_mut(&num) {
            Some(node) => {
                node.hops_away = None;
                node.route = None;
                vec![Event::Node(node.clone())]
            }
            None => Vec::new(),
        });
        Ok(())
    }

    /// A direct message tried again while none of its tries is
    /// acknowledged: along the path known, up to [`DIRECT_TRIES`] in all;
    /// then, the path forgotten, flooded, up to [`FLOOD_TRIES`]; each with
    /// the same timestamp, another try. Given up on after the last, as timed
    /// out.
    async fn retry(&self, mesh: &Mesh, first: Tried, outgoing: OutgoingText) {
        let Tried {
            key,
            stamp,
            id,
            mut estimate,
            mut flood,
        } = first;
        let mut prefix = [0u8; 6];
        prefix.copy_from_slice(&key[..6]);
        let (mut direct, mut flooded) = if flood { (0, 1) } else { (1, 0) };
        let mut attempt = 0u8;
        loop {
            let last = direct + flooded >= DIRECT_TRIES + FLOOD_TRIES
                || (flood || direct >= DIRECT_TRIES) && flooded >= FLOOD_TRIES;
            tokio::time::sleep(waited(estimate, last)).await;
            if !self.awaiting(id) || last {
                break;
            }
            // A room unanswering along its path may have forgotten the
            // radio, as it does when it restarts, rather than the path be
            // gone: logged in to again along it. If it answers, the path
            // stands and is kept, and the post is given up on: the room
            // takes nothing older than that login, so it goes again as
            // another. If it does not, the path goes as for anyone.
            if !flood
                && direct >= DIRECT_TRIES
                && let Some(password) = outgoing.relogin.as_deref()
                && relogin(mesh, outgoing.to, password).await
            {
                break;
            }
            if !flood && direct >= DIRECT_TRIES {
                tracing::info!(
                    node = outgoing.to,
                    "a direct message unanswered on its path, flooded"
                );
                if let Err(error) = self.forget_path(mesh, outgoing.to, &key).await {
                    tracing::warn!(node = outgoing.to, ?error, "a path not forgotten to flood");
                    break;
                }
            }
            attempt = attempt.wrapping_add(1);
            let tried = self
                .scoped(
                    outgoing.scope,
                    self.try_text(&prefix, stamp, attempt & 3, &outgoing.text),
                )
                .await;
            let Ok((tag, next, now_flood)) = tried else {
                break;
            };
            self.pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(
                    tag,
                    Pending {
                        to: outgoing.to,
                        id,
                    },
                );
            // Flooded only now, its path forgotten or never known: in the
            // region the radio floods in.
            if now_flood && flooded == 0 {
                mesh.update(|_| {
                    vec![Event::Flooded {
                        packet_id: u32::from_le_bytes(id),
                    }]
                });
            }
            (estimate, flood) = (next, now_flood);
            if flood {
                flooded += 1;
            } else {
                direct += 1;
            }
        }
        // None acknowledged: its tries waited for no longer.
        let gone = {
            let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            let before = pending.len();
            pending.retain(|_, p| p.id != id);
            pending.len() != before
        };
        if gone {
            mesh.update(|_| {
                vec![Event::Ack(Ack {
                    packet_id: u32::from_le_bytes(id),
                    from: outgoing.to,
                    error: Some("TIMEOUT".to_owned()),
                    way: AckWay::Air,
                })]
            });
        }
    }

    async fn send_now(&self, mesh: &Mesh, outgoing: &OutgoingText) -> Result<Sent, SendError> {
        // No longer than the radio sends whole: on a channel, after its name.
        let name = (outgoing.to == BROADCAST).then(|| own_name(mesh));
        if outgoing.text.len() > text_bytes(name.as_deref()) {
            return Err(SendError::BadText);
        }
        let stamp = outgoing.sent_at.unwrap_or_else(now);
        if outgoing.to == BROADCAST {
            let channel = u8::try_from(outgoing.channel).map_err(|_| SendError::Refused)?;
            let answer = self
                .client
                .ask_one(
                    command::send_channel_text(channel, stamp, &outgoing.text),
                    |r| matches!(r, Response::Ok),
                )
                .await
                .map_err(|_| SendError::NotConnected)?;
            if answer != Response::Ok {
                return Err(SendError::Refused);
            }
            // Nothing will ever say what became of it; an id of its own, as
            // every message kept needs one.
            let me = mesh.read(|s| s.local.as_ref().map_or(0, |l| l.num));
            return Ok(Sent {
                packet_id: message_id(&me.to_be_bytes(), stamp, &outgoing.text),
                acknowledged: false,
                sent_at: Some(stamp),
                flooded: true,
            });
        }
        let key = self
            .keys
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&outgoing.to)
            .copied()
            .ok_or(SendError::Refused)?;
        let mut prefix = [0u8; 6];
        prefix.copy_from_slice(&key[..6]);
        let (tag, estimate, flood) = self.try_text(&prefix, stamp, 0, &outgoing.text).await?;
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(
                tag,
                Pending {
                    to: outgoing.to,
                    id: tag,
                },
            );
        let first = Tried {
            key,
            stamp,
            id: tag,
            estimate,
            flood,
        };
        let (session, mesh, outgoing) = (self.clone(), mesh.clone(), outgoing.clone());
        tokio::spawn(async move { session.retry(&mesh, first, outgoing).await });
        Ok(Sent {
            packet_id: u32::from_le_bytes(tag),
            acknowledged: true,
            sent_at: Some(stamp),
            flooded: flood,
        })
    }
}

impl Mesh {
    /// The open session with a MeshCore radio.
    fn meshcore_session(&self) -> Result<Session, AdminError> {
        self.meshcore
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or(AdminError::NotConnected)
    }

    /// Changes a MeshCore radio's own settings to `wanted`, each only if it
    /// changes, as the radio applies each at once; then reads them back, so
    /// that what is kept is what it took. A refusal stops there: what was
    /// changed before it stays changed. It names the setting refused, as
    /// the API does, and leaves the radio's reason to the log.
    pub async fn meshcore_change(&self, wanted: &Settings) -> Result<(), AdminError> {
        let session = self.meshcore_session()?;
        let _changing = session.settings.lock().await;
        let client = &session.client;
        let current = self
            .read(|state| state.meshcore.clone())
            .ok_or(AdminError::NotConnected)?;
        if wanted.name != current.name {
            client
                .done(command::set_name(&wanted.name))
                .await
                .map_err(refused_at("name"))?;
        }
        if (wanted.lat, wanted.lon) != (current.lat, current.lon) {
            client
                .done(command::set_position(wanted.lat, wanted.lon))
                .await
                .map_err(refused_at("position"))?;
        }
        if wanted.tx_power != current.tx_power {
            client
                .done(command::set_tx_power(wanted.tx_power))
                .await
                .map_err(refused_at("tx_power"))?;
        }
        let radio = |s: &Settings| {
            (
                s.frequency,
                s.bandwidth,
                s.spreading_factor,
                s.coding_rate,
                s.repeat,
            )
        };
        if radio(wanted) != radio(&current) {
            // Repeat goes with them on firmware that has it, or it would
            // be turned off.
            let repeat = current.repeat.map(|now| wanted.repeat.unwrap_or(now));
            client
                .done(command::set_radio_params(
                    wanted.frequency,
                    wanted.bandwidth,
                    wanted.spreading_factor,
                    wanted.coding_rate,
                    repeat,
                ))
                .await
                .map_err(refused_at("radio"))?;
        }
        let other = |s: &Settings| (s.manual_add, s.telemetry, s.location_policy, s.multi_acks);
        if other(wanted) != other(&current) {
            client
                .done(command::set_other_params(
                    wanted.manual_add,
                    wanted.telemetry,
                    wanted.location_policy,
                    wanted.multi_acks,
                ))
                .await
                .map_err(refused_at("other_params"))?;
        }
        if let (Some(mode), true) = (
            wanted.path_hash_mode,
            wanted.path_hash_mode != current.path_hash_mode,
        ) {
            client
                .done(command::set_path_hash_mode(mode))
                .await
                .map_err(refused_at("path_hash_bytes"))?;
        }
        if let (Some((rx_delay, airtime_factor)), true) =
            (wanted.tuning, wanted.tuning != current.tuning)
        {
            client
                .done(command::set_tuning(rx_delay, airtime_factor))
                .await
                .map_err(refused_at("tuning"))?;
        }
        if let (Some((config, max_hops)), true) =
            (wanted.autoadd, wanted.autoadd != current.autoadd)
        {
            client
                .done(command::set_autoadd(config, max_hops))
                .await
                .map_err(refused_at("auto_add"))?;
        }
        if let (Some(scope), true) = (
            &wanted.default_scope,
            wanted.default_scope != current.default_scope,
        ) {
            client
                .done(command::set_default_scope(
                    scope.as_ref().map(|(name, key)| (name.as_str(), key)),
                ))
                .await
                .map_err(refused_at("default_scope"))?;
        }
        if let (Some(pin), true) = (wanted.pin, wanted.pin != current.pin) {
            client
                .done(command::set_device_pin(pin))
                .await
                .map_err(refused_at("bluetooth_pin"))?;
        }
        let gps_on = wanted.gps == Some(true);
        for (what, line) in wanted.console.commands(&current.console, gps_on) {
            let reply = self.meshcore_console(&line).await?;
            // It takes them saying OK, or what it is now; anything else is
            // why not.
            if !(reply.starts_with("OK") || reply.starts_with("> ")) {
                return Err(refused_at(what)(AdminError::Refused(reply)));
            }
        }
        // Its GPS last: on, it says where the radio is from then on.
        if let (Some(on), true) = (wanted.gps, wanted.gps != current.gps) {
            client
                .done(command::set_custom_var("gps", if on { "1" } else { "0" }))
                .await
                .map_err(refused_at("gps"))?;
        }
        self.meshcore_read_back(client).await
    }

    /// Reads a MeshCore radio's settings back, and tells them as on syncing.
    async fn meshcore_read_back(&self, client: &Client) -> Result<(), AdminError> {
        let me = client.start().await.map_err(|_| AdminError::NoAnswer)?;
        let device = client.device().await;
        let extras = client.extras().await;
        let settings = Settings::from(&me, device.as_ref(), extras);
        self.update(|state| {
            if let Some(local) = state.local.as_mut() {
                describe(local, &settings);
            }
            let mut events = Vec::new();
            let own = state.local.as_ref().map(|l| l.num);
            if let Some(node) = own.and_then(|num| state.nodes.get_mut(&num)) {
                if let Some(user) = node.user.as_mut() {
                    user.long_name.clone_from(&settings.name);
                }
                node.position = position(settings.lat, settings.lon);
                events.push(Event::Node(node.clone()));
            }
            state.meshcore = Some(settings);
            events.push(Event::Synced);
            events
        });
        Ok(())
    }

    /// Puts where a MeshCore radio says it is in its adverts, in millionths
    /// of a degree, as its settings do, and keeps it as its own node's: the
    /// radio writes it to its storage, so not to be done often.
    pub async fn meshcore_position(&self, lat: i32, lon: i32) -> Result<(), AdminError> {
        let session = self.meshcore_session()?;
        // Not while the settings change: they were read from before it.
        let _changing = session.settings.lock().await;
        session.client.done(command::set_position(lat, lon)).await?;
        self.update(|state| {
            if let Some(settings) = state.meshcore.as_mut() {
                settings.lat = lat;
                settings.lon = lon;
            }
            let own = state.local.as_ref().map(|l| l.num);
            let Some(node) = own.and_then(|num| state.nodes.get_mut(&num)) else {
                return Vec::new();
            };
            node.position = position(lat, lon);
            vec![Event::Node(node.clone())]
        });
        Ok(())
    }

    /// Where a MeshCore radio says it is in its adverts, in millionths of a
    /// degree, as it last said.
    pub fn meshcore_advert_position(&self) -> Option<(i32, i32)> {
        self.read(|state| state.meshcore.as_ref().map(|s| (s.lat, s.lon)))
    }

    /// A MeshCore radio's figures, asked for now.
    pub async fn meshcore_status(&self) -> Result<Status, AdminError> {
        self.meshcore_session()?.client.status().await
    }

    /// What battery a MeshCore radio has, as its user says: how full it is
    /// told again at once, from the voltage it last said, and as it says it
    /// from now on.
    pub fn set_chemistry(&self, chemistry: Chemistry) {
        self.update(|state| {
            state.chemistry = chemistry;
            let own = state.local.as_ref().map(|l| l.num);
            let Some(node) = own.and_then(|num| state.nodes.get_mut(&num)) else {
                return Vec::new();
            };
            // Kept in volts, as the node has it: back to millivolts, whole.
            let Some(millivolts) = node.voltage.map(|v| (v * 1000.0).round() as u16) else {
                return Vec::new();
            };
            let level = battery_level(millivolts, chemistry);
            if node.battery_level == level {
                return Vec::new();
            }
            node.battery_level = level;
            vec![Event::Node(node.clone())]
        });
    }

    /// A MeshCore radio's battery, asked for now and kept as its own
    /// node's, as a Meshtastic radio tells its own: its voltage, and how full
    /// it is, as [`battery_level`] guesses it. Told as the node, when it
    /// changes. How full it is, if it can be told.
    pub async fn meshcore_battery(&self) -> Result<Option<u32>, AdminError> {
        let millivolts = self.meshcore_session()?.client.battery().await?;
        let level = battery_level(millivolts, self.read(|state| state.chemistry));
        self.update(|state| {
            let own = state.local.as_ref().map(|l| l.num);
            let Some(node) = own.and_then(|num| state.nodes.get_mut(&num)) else {
                return Vec::new();
            };
            let voltage = (millivolts >= MIN_BATTERY_MV).then(|| f32::from(millivolts) / 1000.0);
            if node.battery_level == level && node.voltage == voltage {
                return Vec::new();
            }
            node.battery_level = level;
            node.voltage = voltage;
            vec![Event::Node(node.clone())]
        });
        Ok(level)
    }

    /// The seconds a MeshCore radio has spent sending and receiving since it
    /// started, asked for now; none if its firmware does not say.
    pub async fn meshcore_airtime(&self) -> Result<Option<(u32, u32)>, AdminError> {
        self.meshcore_session()?.client.airtime().await
    }

    /// A MeshCore radio's radio figures alone, asked for now: light enough
    /// to ask every second or two, as its noise floor is measured anew
    /// every two seconds.
    pub async fn meshcore_radio_stats(&self) -> Result<Option<Stats>, AdminError> {
        self.meshcore_session()?.client.radio_stats().await
    }

    /// What a MeshCore radio's own sensors read, asked for now.
    pub async fn meshcore_own_telemetry(&self) -> Result<Vec<answers::Reading>, AdminError> {
        self.meshcore_session()?.client.own_telemetry().await
    }

    /// Has the radio keep a contact, as a link gives it: its key, kind and
    /// name; no path known, nowhere. Updated if it was one already. Its
    /// node number.
    pub async fn meshcore_add_contact(
        &self,
        key: [u8; 32],
        kind: u8,
        name: &str,
    ) -> Result<u32, AdminError> {
        let session = self.meshcore_session()?;
        let at = now();
        let contact = Contact {
            public_key: key,
            kind,
            flags: 0,
            path_len: -1,
            path: Vec::new(),
            name: name.to_owned(),
            last_advert: at,
            lat: 0,
            lon: 0,
            last_modified: at,
        };
        self.meshcore_put_contact(&session, contact).await
    }

    /// Has the radio keep a contact as given, updated if it was one already,
    /// and tells it: what was known of it before, where it is above all,
    /// stays. Its node number.
    async fn meshcore_put_contact(
        &self,
        session: &Session,
        contact: Contact,
    ) -> Result<u32, AdminError> {
        session.client.done(command::add_contact(&contact)).await?;
        remember_keys(session, std::slice::from_ref(&contact));
        let node = node_from(&contact);
        let num = node.num;
        self.update(|state| {
            // What was known of it before, where it is above all, stays.
            let node = match state.nodes.get(&num) {
                Some(known) => Node {
                    user: node.user,
                    on_radio: Some(true),
                    ..known.clone()
                },
                None => node,
            };
            state.nodes.insert(num, node.clone());
            vec![Event::Node(node)]
        });
        Ok(num)
    }

    /// Has the radio keep a node it does not, which it was heard of: one
    /// that advertised and it did not add, or that it was had forget. As
    /// a link adds one: its key, kind and name, no path known. Or one that
    /// answered a discovery and was never heard advertising: see
    /// [`Self::meshcore_keep_found`].
    pub async fn meshcore_keep(&self, num: u32) -> Result<(), AdminError> {
        let session = self.meshcore_session()?;
        if self.read(|state| state.local.as_ref().map(|l| l.num)) == Some(num) {
            return Err(AdminError::OwnNode);
        }
        let heard = self.read(|state| {
            let user = state.nodes.get(&num)?.user.as_ref()?;
            Some((
                kind_of(&user.role),
                user.long_name.clone(),
                <[u8; 32]>::try_from(user.public_key.as_slice()).ok(),
            ))
        });
        let Some((kind, name, known)) = heard else {
            return self.meshcore_keep_found(&session, num).await;
        };
        // The session's, as heard; or, had forget, the one kept of it.
        let key = match self.meshcore_key(&session, num) {
            Ok(key) => key,
            Err(_) => known.ok_or(AdminError::UnknownNode)?,
        };
        self.meshcore_add_contact(key, kind, &name)
            .await
            .map(|_| ())
    }

    /// Has the radio keep a node that answered a discovery and was never
    /// heard advertising: by its whole key and kind, as it answered, and
    /// its id for a name until it advertises, as the firmware then puts in
    /// its name and place; straight, as it was heard. Its advert said to be
    /// of none of its time, not to be taken for a replay of a later one.
    async fn meshcore_keep_found(&self, session: &Session, num: u32) -> Result<(), AdminError> {
        let (key, kind) = session
            .found
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&num)
            .copied()
            .ok_or(AdminError::UnknownNode)?;
        let contact = Contact {
            public_key: key,
            kind,
            flags: 0,
            path_len: 0,
            path: Vec::new(),
            name: format!("!{num:08x}"),
            last_advert: 0,
            lat: 0,
            lon: 0,
            last_modified: now(),
        };
        self.meshcore_put_contact(session, contact)
            .await
            .map(|_| ())
    }

    /// The whole key of a contact, by its node number.
    fn meshcore_key(&self, session: &Session, num: u32) -> Result<[u8; 32], AdminError> {
        session
            .keys
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&num)
            .copied()
            .ok_or(AdminError::UnknownNode)
    }

    /// Marks a contact a favourite of the radio, or no longer, as the firmware
    /// keeps it: the lowest bit of its flags, the rest of them (who may ask
    /// it for telemetry) as they are. A favourite is never the one let go to
    /// make room. The contact is read from the radio and written back whole,
    /// as it is there now.
    pub(crate) async fn meshcore_favorite(
        &self,
        num: u32,
        favorite: bool,
    ) -> Result<(), AdminError> {
        let session = self.meshcore_session()?;
        if self.read(|state| state.local.as_ref().map(|l| l.num)) == Some(num) {
            return Err(AdminError::OwnNode);
        }
        let key = self.meshcore_key(&session, num)?;
        let mut contact = contact_now(&session, &key)
            .await?
            .ok_or(AdminError::UnknownNode)?;
        contact.flags = (contact.flags & !1) | u8::from(favorite);
        contact.last_modified = now();
        session.client.done(command::add_contact(&contact)).await?;
        self.update(|state| match state.nodes.get_mut(&num) {
            Some(node) => {
                node.favorite = favorite;
                vec![Event::Node(node.clone())]
            }
            None => Vec::new(),
        });
        Ok(())
    }

    /// What a contact may ask the radio for of its telemetry, as the radio
    /// has it now: [`TELEMETRY_BASE`], [`TELEMETRY_LOCATION`] and
    /// [`TELEMETRY_ENVIRONMENT`], as bits, which the firmware keeps above
    /// the favourite's in the contact's flags. They count for each kind the
    /// radio shares with those allowed only.
    pub async fn meshcore_telemetry_access(&self, num: u32) -> Result<u8, AdminError> {
        let session = self.meshcore_session()?;
        if self.read(|state| state.local.as_ref().map(|l| l.num)) == Some(num) {
            return Err(AdminError::OwnNode);
        }
        let key = self.meshcore_key(&session, num)?;
        let contact = contact_now(&session, &key)
            .await?
            .ok_or(AdminError::UnknownNode)?;
        Ok(access_of(contact.flags))
    }

    /// Lets a contact ask the radio for what of its telemetry is said, as
    /// [`Mesh::meshcore_telemetry_access`] reads it, and no more: the rest
    /// of the contact as the radio has it now, its favourite's bit with it.
    pub async fn meshcore_set_telemetry_access(
        &self,
        num: u32,
        access: u8,
    ) -> Result<(), AdminError> {
        let session = self.meshcore_session()?;
        if self.read(|state| state.local.as_ref().map(|l| l.num)) == Some(num) {
            return Err(AdminError::OwnNode);
        }
        let key = self.meshcore_key(&session, num)?;
        let mut contact = contact_now(&session, &key)
            .await?
            .ok_or(AdminError::UnknownNode)?;
        contact.flags = with_access(contact.flags, access);
        contact.last_modified = now();
        session.client.done(command::add_contact(&contact)).await
    }

    /// Ignores a node, or no longer, which a MeshCore radio does not know
    /// how to: meshctl keeps the mark, whether the radio has the contact or
    /// not, and leaves out what it says, direct or in a channel. The radio
    /// hears it and passes it on all the same.
    pub(crate) fn meshcore_ignore(&self, num: u32, ignored: bool) -> Result<(), AdminError> {
        if self.read(|state| state.local.as_ref().map(|l| l.num)) == Some(num) {
            return Err(AdminError::OwnNode);
        }
        if !self.read(|state| state.nodes.contains_key(&num)) {
            return Err(AdminError::UnknownNode);
        }
        self.update(|state| match state.nodes.get_mut(&num) {
            Some(node) => {
                node.ignored = ignored;
                vec![Event::Node(node.clone())]
            }
            None => Vec::new(),
        });
        Ok(())
    }

    /// Reads a contact again from the radio, as it has it now, and takes it
    /// for the node: whatever was known of it here gone first, by whoever
    /// asks. One the radio does not have is left as it is.
    pub(crate) async fn meshcore_reread(&self, num: u32) -> Result<(), AdminError> {
        let session = self.meshcore_session()?;
        let key = self.meshcore_key(&session, num)?;
        let Some(contact) = contact_now(&session, &key).await? else {
            return Ok(());
        };
        remember_keys(&session, std::slice::from_ref(&contact));
        let node = Node {
            on_radio: Some(true),
            ..node_from(&contact)
        };
        self.update(|state| vec![Event::Node(put_contact(state, node))]);
        Ok(())
    }

    /// Sets its clock to the host's, if it is behind: refused if it is
    /// ahead, as it cannot be set back.
    pub(crate) async fn meshcore_set_clock(&self) -> Result<(), AdminError> {
        let session = self.meshcore_session()?;
        let offset = session
            .client
            .keep_time()
            .await
            .ok_or(AdminError::NoAnswer)?;
        self.update(|state| state.clock_said(Some(offset), now()));
        if offset > i64::from(CLOCK_SLACK) {
            return Err(AdminError::Refused("CLOCK_AHEAD".to_owned()));
        }
        Ok(())
    }

    /// Has the radio forget a contact. Here it stays, as not in the radio's
    /// list.
    pub(crate) async fn meshcore_remove_contact(&self, num: u32) -> Result<(), AdminError> {
        let session = self.meshcore_session()?;
        if self.read(|state| state.local.as_ref().map(|l| l.num)) == Some(num) {
            return Err(AdminError::OwnNode);
        }
        let key = self.meshcore_key(&session, num)?;
        forgotten(session.client.done(command::remove_contact(&key)).await)?;
        session
            .keys
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&num);
        self.update(|state| match state.nodes.get_mut(&num) {
            Some(node) => {
                node.on_radio = Some(false);
                vec![Event::Node(node.clone())]
            }
            None => Vec::new(),
        });
        Ok(())
    }

    /// Has the radio forget the path to a contact: the next message to it
    /// floods to find one.
    pub async fn meshcore_reset_path(&self, num: u32) -> Result<(), AdminError> {
        let session = self.meshcore_session()?;
        let key = self.meshcore_key(&session, num)?;
        session.forget_path(self, num, &key).await
    }

    /// Has the radio go to a contact along a route given by hand: through
    /// those repeaters, in that order, or straight to it if none; it keeps
    /// it until it learns another, or is told to forget it. The contact is
    /// read from the radio and written back whole, its path changed.
    pub async fn meshcore_set_route(&self, num: u32, route: ContactPath) -> Result<(), AdminError> {
        self.route_to(num, route, false).await.map(|_| ())
    }

    /// Has the radio go to a contact along a route found for it, as
    /// [`Mesh::meshcore_set_route`] does, only if it keeps none to it now,
    /// read from it: one it has, learnt or given, it goes on with. Whether
    /// it took this one.
    pub async fn meshcore_adopt_route(
        &self,
        num: u32,
        route: ContactPath,
    ) -> Result<bool, AdminError> {
        self.route_to(num, route, true).await
    }

    async fn route_to(
        &self,
        num: u32,
        route: ContactPath,
        if_none: bool,
    ) -> Result<bool, AdminError> {
        let path_len = route_len(&route).ok_or_else(|| AdminError::Refused("route".into()))?;
        let session = self.meshcore_session()?;
        if self.read(|state| state.local.as_ref().map(|l| l.num)) == Some(num) {
            return Err(AdminError::OwnNode);
        }
        let key = self.meshcore_key(&session, num)?;
        let Some(mut contact) = contact_now(&session, &key).await? else {
            return Err(AdminError::UnknownNode);
        };
        if if_none && contact.path_len.cast_unsigned() != NO_PATH {
            return Ok(false);
        }
        contact.path_len = path_len.cast_signed();
        contact.path.clone_from(&route.path);
        contact.last_modified = now();
        session.client.done(command::add_contact(&contact)).await?;
        remember_keys(&session, std::slice::from_ref(&contact));
        self.update(|state| match state.nodes.get_mut(&num) {
            Some(node) => {
                node.hops_away = hops(path_len);
                node.route = Some(route);
                vec![Event::Node(node.clone())]
            }
            None => Vec::new(),
        });
        Ok(true)
    }

    /// Asks a sensor the radio logged in to what it kept of its readings
    /// over the last `seconds`: the lowest, the highest and the mean of each.
    /// The id it goes by, which its answer comes as a [`Event::Reply`] with.
    pub async fn meshcore_series(&self, num: u32, seconds: u32) -> Result<AskSent, AdminError> {
        let session = self.meshcore_session()?;
        let key = self.meshcore_key(&session, num)?;
        // From so long ago until now, and two bytes the firmware keeps for
        // what it may take besides, none yet.
        let mut data = vec![request::SERIES];
        data.extend_from_slice(&seconds.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(&[0, 0]);
        self.send_asked(
            &session,
            num,
            Asking::Series(seconds),
            command::send_binary_request(&key, &data),
        )
        .await
    }

    /// Asks a contact the way to it and back, flooded: found, they come as
    /// an [`Event::Reply`] with the id it gives. The radio keeps the path it
    /// had, if any: the firmware takes none from the answer, which
    /// [`Mesh::meshcore_adopt_route`] gives it.
    pub async fn meshcore_discover(&self, num: u32) -> Result<AskSent, AdminError> {
        let session = self.meshcore_session()?;
        let key = self.meshcore_key(&session, num)?;
        self.send_asked(
            &session,
            num,
            Asking::Route,
            command::send_path_discovery(&key),
        )
        .await
    }

    /// The way to a node and back, as a login flooded to it found them, if
    /// it did: its answer comes as a path back, with the way there in it,
    /// which the radio keeps for the node, and the way it came along, heard;
    /// as a route search would have found, which is no more than a request
    /// flooded so. None if no path back came from it since then, or more
    /// than one did of nodes its key starts alike with; nor if the radio
    /// keeps no way to it.
    pub async fn meshcore_login_route(
        &self,
        num: u32,
        since: std::time::Instant,
    ) -> Result<Option<(Vec<Vec<u8>>, Vec<Vec<u8>>)>, AdminError> {
        let session = self.meshcore_session()?;
        let key = self.meshcore_key(&session, num)?;
        let since = Instant::from_std(since);
        let back = {
            let returns = session
                .path_returns
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let mut its = returns
                .iter()
                .filter(|r| r.from == key[0] && r.heard >= since);
            // Its first copy, as the radio took it; another packet, not
            // told apart from it.
            let Some(first) = its.next().cloned() else {
                return Ok(None);
            };
            if its.any(|r| r.key != first.key) {
                return Ok(None);
            }
            first
        };
        let Some(contact) = contact_now(&session, &key).await? else {
            return Ok(None);
        };
        remember_keys(&session, std::slice::from_ref(&contact));
        let path_len = contact.path_len.cast_unsigned();
        if path_len == NO_PATH {
            return Ok(None);
        }
        let hops = |len: u8, hashes: &[u8]| {
            hashes
                .chunks(usize::from(len >> 6) + 1)
                .map(<[u8]>::to_vec)
                .collect::<Vec<_>>()
        };
        Ok(Some((
            hops(path_len, &contact.path),
            hops(back.path_len, &back.path),
        )))
    }

    /// Asks a node something with no login, as an anonymous request: it goes
    /// direct, on the path the radio knows, with the way back in it, as a
    /// node answers only those. The id it goes by, which its answer comes
    /// as a [`Event::Reply`] with.
    pub async fn meshcore_ask(&self, num: u32, kind: u8) -> Result<AskSent, AdminError> {
        let session = self.meshcore_session()?;
        let key = self.meshcore_key(&session, num)?;
        let (path_len, path) = session
            .paths
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&num)
            .cloned()
            .ok_or(AdminError::UnknownNode)?;
        if path_len == NO_PATH {
            return Err(AdminError::NoPath);
        }
        // The way back: the same hashes, the other way round.
        let size = usize::from(path_len >> 6) + 1;
        let mut request = vec![kind, path_len];
        for hash in path.chunks(size).rev() {
            request.extend_from_slice(hash);
        }
        self.send_asked(
            &session,
            num,
            Asking::Anonymous(kind),
            command::send_anon_request(&key, &request),
        )
        .await
    }

    /// Asks a node the radio logged in to something, as the firmware numbers
    /// it in [`request`]: what a guest may ask, or an admin. The id it goes
    /// by, which its answer comes as a [`Event::Reply`] with; a node that
    /// does not take it, or one not logged in to, says nothing.
    pub async fn meshcore_request(&self, num: u32, what: u8) -> Result<AskSent, AdminError> {
        let session = self.meshcore_session()?;
        let key = self.meshcore_key(&session, num)?;
        let data = match what {
            // All the sensors it lets this login read: the mask the firmware
            // takes inverted, none masked.
            request::TELEMETRY => vec![what, 0, 0, 0],
            // As many as an answer holds, the strongest first, each by the
            // four bytes of its key a node number is made of, and four bytes
            // of chance to make the packet one of its own.
            request::NEIGHBOURS => {
                let chance = now().to_le_bytes();
                let mut data = vec![what, 0, NEIGHBOURS_ASKED, 0, 0, 2, 4];
                data.extend_from_slice(&chance);
                data
            }
            request::ACCESS_LIST => vec![what, 0, 0],
            _ => vec![what],
        };
        self.send_asked(
            &session,
            num,
            Asking::LoggedIn(what),
            command::send_binary_request(&key, &data),
        )
        .await
    }

    /// Asks a repeater or a sensor the radio logged in to, to read at least,
    /// to send its telemetry of its own accord for `seconds`, each time a
    /// reading `watched` moves further than asked: by a tag of its own, which
    /// what it sends is known by, as an [`Event::Pushed`]. The id the
    /// request goes by, whose answer comes as an [`Event::Reply`] with
    /// [`crate::mesh::Answer::Subscribed`]; a node that does not take it,
    /// older or logged in to as a guest, says nothing.
    pub async fn meshcore_subscribe(
        &self,
        num: u32,
        seconds: u16,
        watched: Watched,
    ) -> Result<u32, AdminError> {
        let session = self.meshcore_session()?;
        let key = self.meshcore_key(&session, num)?;
        let deltas = watched.lpp();
        if deltas.is_empty() {
            return Err(AdminError::Refused("NOTHING_WATCHED".to_owned()));
        }
        // A tag of its own, the node's again if it had one: of whom and
        // when, as a ping's, with its highest bit set, as the radio's own
        // tags, its clock, will not have theirs for a long while.
        let tag = {
            let mut pushes = session.pushes.lock().unwrap_or_else(|e| e.into_inner());
            let had = pushes.iter().find(|(_, n)| **n == num).map(|(t, _)| *t);
            let mut seed = ping_tag(num) | 0x8000_0000;
            let tag = had.unwrap_or_else(|| {
                loop {
                    let tag = seed.to_le_bytes();
                    if !pushes.contains_key(&tag) {
                        break tag;
                    }
                    seed = seed.wrapping_add(1) | 0x8000_0000;
                }
            });
            pushes.insert(tag, num);
            tag
        };
        // Its tag, for how long, a byte the firmware keeps, and the readings
        // watched.
        let mut data = vec![request::SUBSCRIBE];
        data.extend_from_slice(&tag);
        data.extend_from_slice(&seconds.min(SUBSCRIBE_MAX_SECONDS).to_le_bytes());
        data.push(0);
        data.push(u8::try_from(deltas.len()).unwrap_or(u8::MAX));
        data.extend_from_slice(&deltas);
        self.send_asked(
            &session,
            num,
            Asking::LoggedIn(request::SUBSCRIBE),
            command::send_binary_request(&key, &data),
        )
        .await
        .map(|sent| sent.id)
    }

    /// Asks a node to stop sending its telemetry of its own accord; what it
    /// sends after, if anything, is no longer taken. The id the request goes
    /// by, as [`Mesh::meshcore_subscribe`]'s.
    pub async fn meshcore_unsubscribe(&self, num: u32) -> Result<u32, AdminError> {
        let session = self.meshcore_session()?;
        let key = self.meshcore_key(&session, num)?;
        session
            .pushes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|_, n| *n != num);
        self.send_asked(
            &session,
            num,
            Asking::LoggedIn(request::UNSUBSCRIBE),
            command::send_binary_request(&key, &[request::UNSUBSCRIBE]),
        )
        .await
        .map(|sent| sent.id)
    }

    /// Sends a request once the radio waits for no other answer, and keeps
    /// it waiting for this one, as long as the radio expects it to take and
    /// at least [`ASK_WAIT`]: another would make it forget it. Given up on
    /// then, as [`Event::Unanswered`], if it has not been answered. Its tag.
    async fn send_asked(
        &self,
        session: &Session,
        num: u32,
        what: Asking,
        command: Vec<u8>,
    ) -> Result<AskSent, AdminError> {
        let waiting = Arc::clone(&session.waiting).lock_owned().await;
        let answer = session
            .client
            .ask_one(command, |r| matches!(r, Response::MessageSent { .. }))
            .await;
        let (tag, timeout_ms) = match answer {
            Ok(Response::MessageSent {
                tag, timeout_ms, ..
            }) => (tag, timeout_ms),
            Ok(Response::Error(code)) => {
                return Err(AdminError::Refused(error_name(code).to_owned()));
            }
            Ok(_) => return Err(AdminError::Refused("UNEXPECTED".to_owned())),
            Err("the radio did not answer") => return Err(AdminError::NoAnswer),
            Err(_) => return Err(AdminError::NotConnected),
        };
        let (answered, told) = tokio::sync::oneshot::channel();
        session
            .asked
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(
                tag,
                Asked {
                    from: num,
                    what,
                    answered: Some(answered),
                },
            );
        let wait = Duration::from_millis(u64::from(timeout_ms) * 2).max(ASK_WAIT);
        tracing::debug!(num, ?what, timeout_ms, "a request sent");
        let (asked, mesh) = (Arc::clone(&session.asked), self.clone());
        tokio::spawn(async move {
            let timed_out = tokio::time::timeout(wait, told).await.is_err();
            drop(waiting);
            let lost = timed_out
                && asked
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&tag)
                    .is_some();
            if lost {
                mesh.update(|_| {
                    vec![Event::Unanswered {
                        request_id: u32::from_le_bytes(tag),
                        from: num,
                    }]
                });
            }
        });
        Ok(AskSent {
            id: u32::from_le_bytes(tag),
            wait,
        })
    }

    /// Runs a command on the radio's own console, as its CLI takes them: its
    /// answer, told as an [`Event::Console`] of its own node too.
    /// [`AdminError::Unsupported`] on firmware before 14, which has none.
    pub async fn meshcore_run(&self, command: &str) -> Result<String, AdminError> {
        let text = self.meshcore_console(command).await?;
        let me = self.read(|state| state.local.as_ref().map(|l| l.num));
        if let Some(me) = me {
            let told = text.clone();
            self.update(|_| {
                vec![Event::Console {
                    from: me,
                    text: told,
                    at: now(),
                    command: Some(command.to_owned()),
                }]
            });
        }
        Ok(text)
    }

    /// Runs a command on the radio's own console, as
    /// [`Self::meshcore_run`], told to no one: what meshctl asks of it for
    /// itself, secrets and all.
    pub async fn meshcore_console(&self, command: &str) -> Result<String, AdminError> {
        let session = self.meshcore_session()?;
        let answer = session
            .client
            .ask_one(command::run_command(command), |r| {
                matches!(r, Response::CliReply(_))
            })
            .await;
        match answer {
            Ok(Response::CliReply(text)) => Ok(text),
            Ok(Response::Error(1)) => Err(AdminError::Unsupported),
            Ok(Response::Error(code)) => Err(AdminError::Refused(error_name(code).to_owned())),
            Ok(_) => Err(AdminError::Refused("UNEXPECTED".to_owned())),
            Err("the radio did not answer") => Err(AdminError::NoAnswer),
            Err(_) => Err(AdminError::NotConnected),
        }
    }

    /// Changes some of the radio's own settings by its console, as
    /// [`Self::meshcore_console`], one command after another, and has it
    /// start again then if `reboot`: all in the settings' turn, so that no
    /// other change goes in between, nor is cut short by its starting
    /// again. A command it does not take, answering anything but `> `, as
    /// its settings do, stops there, with what it said.
    pub async fn meshcore_configure(
        &self,
        commands: &[String],
        reboot: bool,
    ) -> Result<(), AdminError> {
        let session = self.meshcore_session()?;
        let _changing = session.settings.lock().await;
        for command in commands {
            let reply = self.meshcore_console(command).await?;
            if !reply.starts_with("> ") {
                return Err(AdminError::Refused(reply));
            }
        }
        if reboot {
            // It says nothing, and is gone a moment, its link with it: a
            // moment is waited, and whatever happens is as expected.
            let _ = session
                .client
                .ask(
                    command::run_command("reboot"),
                    |_| false,
                    Duration::from_secs(1),
                )
                .await;
        }
        Ok(())
    }

    /// Has the radio itself reboot, shut down or go back to the factory's
    /// settings. None of them answers: its link goes for a moment, or, shut
    /// down, until someone switches it on. Forgetting its nodes is not
    /// among them.
    pub async fn meshcore_act(&self, action: crate::radio::NodeAction) -> Result<(), AdminError> {
        use crate::radio::NodeAction as A;
        let session = self.meshcore_session()?;
        // In the settings' turn: no change is cut short by it.
        let _changing = session.settings.lock().await;
        let command = match action {
            A::Reboot => command::reboot(),
            A::Shutdown => command::run_command("poweroff"),
            A::FactoryReset => command::factory_reset(),
            A::ForgetNodes => return Err(AdminError::Unsupported),
        };
        // A moment is waited, and whatever happens is as expected, its link
        // closing above all; an error said at once is not.
        match session
            .client
            .ask(command, |_| false, Duration::from_secs(1))
            .await
        {
            Ok(answers) => match answers.last() {
                Some(Response::Error(code)) => {
                    Err(AdminError::Refused(error_name(*code).to_owned()))
                }
                _ => Ok(()),
            },
            Err(_) => Ok(()),
        }
    }

    /// Whether a node is a companion, whose console takes commands of its
    /// own kind, from contacts it lets, with no login.
    fn companion(&self, num: u32) -> bool {
        self.read(|state| {
            state
                .nodes
                .get(&num)
                .and_then(|n| n.user.as_ref())
                .is_some_and(|u| u.role == "CHAT")
        })
    }

    /// Sends a command to the console of a node the radio logged in to as
    /// its admin: it answers, to its admin only, as an [`Event::Console`].
    /// Nothing says it arrived.
    pub async fn meshcore_command(&self, num: u32, command: &str) -> Result<(), AdminError> {
        let session = self.meshcore_session()?;
        let key = self.meshcore_key(&session, num)?;
        let mut prefix = [0u8; 6];
        prefix.copy_from_slice(&key[..6]);
        let answer = session
            .client
            .ask_one(
                command::send_command(&prefix, command, self.companion(num)),
                |r| matches!(r, Response::MessageSent { .. }),
            )
            .await;
        match answer {
            Ok(Response::MessageSent { .. }) => Ok(()),
            Ok(Response::Error(code)) => Err(AdminError::Refused(error_name(code).to_owned())),
            Ok(_) => Err(AdminError::Refused("UNEXPECTED".to_owned())),
            Err("the radio did not answer") => Err(AdminError::NoAnswer),
            Err(_) => Err(AdminError::NotConnected),
        }
    }

    /// Runs a command typed for the console of a node the radio logged in to
    /// as its admin, as [`Self::meshcore_remote`], sent once: its answer,
    /// none if it said nothing, told as an [`Event::Console`] with the
    /// command it answers, an empty text for nothing.
    pub async fn meshcore_typed(
        &self,
        num: u32,
        command: &str,
    ) -> Result<Option<String>, AdminError> {
        let said = match self.meshcore_remote(num, command, false).await {
            Ok(said) => Some(said),
            Err(AdminError::NoAnswer) => None,
            Err(error) => return Err(error),
        };
        let text = said.clone().unwrap_or_default();
        let command = command.to_owned();
        self.update(|_| {
            vec![Event::Console {
                from: num,
                text,
                at: now(),
                command: Some(command),
            }]
        });
        Ok(said)
    }

    /// Runs a command on the console of a node the radio logged in to as its
    /// admin, and waits for its answer, told to no one else: with a prefix
    /// of its own, which the node says back (firmware 1.10 on), to tell its
    /// answer from any other. One at a time. Nothing says it arrived: sent
    /// again once if `again`, for a command that does the same twice, as a
    /// `get` or a `set`, under a new prefix; [`AdminError::NoAnswer`] if
    /// nothing comes.
    pub async fn meshcore_remote(
        &self,
        num: u32,
        command: &str,
        again: bool,
    ) -> Result<String, AdminError> {
        let session = self.meshcore_session()?;
        let key = self.meshcore_key(&session, num)?;
        let mut prefix = [0u8; 6];
        prefix.copy_from_slice(&key[..6]);
        let companion = self.companion(num);
        let _turn = Arc::clone(&session.remote_turn).lock_owned().await;
        for _ in 0..if again { 2 } else { 1 } {
            let tag = remote_tag(&mut session.remote_tag.lock().unwrap_or_else(|e| e.into_inner()));
            let (tell, told) = tokio::sync::oneshot::channel();
            session
                .remote
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert((num, tag), tell);
            let forget = || {
                session
                    .remote
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&(num, tag));
            };
            let text = format!("{}{}|{command}", char::from(tag[0]), char::from(tag[1]));
            let answer = session
                .client
                .ask_one(command::send_command(&prefix, &text, companion), |r| {
                    matches!(r, Response::MessageSent { .. })
                })
                .await;
            let wait = match answer {
                Ok(Response::MessageSent { timeout_ms, .. }) => {
                    Duration::from_millis(u64::from(timeout_ms) * 2)
                        .clamp(REMOTE_WAIT, REMOTE_WAIT_MOST)
                }
                failed => {
                    forget();
                    return Err(match failed {
                        Ok(Response::Error(code)) => {
                            AdminError::Refused(error_name(code).to_owned())
                        }
                        Ok(_) => AdminError::Refused("UNEXPECTED".to_owned()),
                        Err("the radio did not answer") => AdminError::NoAnswer,
                        Err(_) => AdminError::NotConnected,
                    });
                }
            };
            match tokio::time::timeout(wait, told).await {
                Ok(Ok(said)) => return Ok(said),
                _ => forget(),
            }
        }
        Err(AdminError::NoAnswer)
    }

    /// Pings a repeater, a room or a sensor: a trace to it and back, which
    /// needs no login. It goes straight, a single hop, whatever the route
    /// kept to it, which it leaves as it was: it comes back only from one
    /// that hears the radio straight and passes packets on, as a repeater
    /// does, and a room or a sensor only when set to. Its tag, which its
    /// answer comes as a [`Event::Reply`] with; [`AdminError::Unsupported`]
    /// for a companion, which passes nothing on out of the box.
    pub async fn meshcore_ping(&self, num: u32) -> Result<AskSent, AdminError> {
        let session = self.meshcore_session()?;
        let key = self.meshcore_key(&session, num)?;
        let passes_on = self.read(|state| {
            state
                .nodes
                .get(&num)
                .and_then(|n| n.user.as_ref())
                .is_some_and(|u| matches!(u.role.as_str(), "REPEATER" | "ROOM" | "SENSOR"))
        });
        if !passes_on {
            return Err(AdminError::Unsupported);
        }
        // Its hash as long as a trace takes, eight bytes, so that no other
        // node in reach whose key starts as its does answers for it: on a
        // radio that knows of hashes of more than one byte. One that does
        // not reads a trace's hashes as one byte each.
        let wide = self
            .read(|state| state.meshcore.as_ref().map(|s| s.path_hash_mode.is_some()))
            .unwrap_or(false);
        let mode = if wide { 3 } else { 0 };
        let size = 1usize << mode;
        self.send_trace(&session, num, mode, key[..size].to_vec(), None)
            .await
    }

    /// Traces the way to a repeater, a room or a sensor and back, along the
    /// path the radio keeps to it, of a hop at least, or along the one
    /// given: each hop on it passes it on with the SNR it heard it at. A
    /// room or a sensor passes it back only when set to repeat, which it is
    /// not out of the box. Its tag, which its answer comes as an
    /// [`Event::Traced`] with; [`AdminError::NoPath`] for one with no such
    /// path, [`AdminError::Unsupported`] for a node that passes nothing on.
    pub async fn meshcore_traceroute(
        &self,
        num: u32,
        along: Option<TracePath>,
    ) -> Result<AskSent, AdminError> {
        let session = self.meshcore_session()?;
        let key = self.meshcore_key(&session, num)?;
        let passes_on = self.read(|state| {
            state
                .nodes
                .get(&num)
                .and_then(|n| n.user.as_ref())
                .is_some_and(|u| matches!(u.role.as_str(), "REPEATER" | "ROOM" | "SENSOR"))
        });
        if !passes_on {
            return Err(AdminError::Unsupported);
        }
        if let Some(along) = along {
            return self.trace_along(&session, num, &key, along).await;
        }
        let (path_len, path) = session
            .paths
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&num)
            .cloned()
            .ok_or(AdminError::UnknownNode)?;
        if path_len == NO_PATH || path_len & 0x3f == 0 {
            return Err(AdminError::NoPath);
        }
        // The path's hashes as a trace takes them, 1, 2, 4 or 8 bytes: a
        // three-byte one as its first two, as only three are known.
        let kept = usize::from(path_len >> 6) + 1;
        let mode = if kept >= 2 { 1 } else { 0 };
        let size = 1usize << mode;
        let relays: Vec<Vec<u8>> = path.chunks(kept).map(|h| h[..size].to_vec()).collect();
        // There through the relays to the node, and back the same way.
        let hops: Vec<Vec<u8>> = relays
            .iter()
            .cloned()
            .chain([key[..size].to_vec()])
            .chain(relays.iter().rev().cloned())
            .collect();
        self.send_trace(&session, num, mode, hops.concat(), Some(hops))
            .await
    }

    /// Traces the way along a route given to a node known by no more than
    /// the start of its key, the route's last hop, and back: as
    /// [`Mesh::meshcore_traceroute`] does, to node 0.
    pub async fn meshcore_trace_to_hash(&self, along: TracePath) -> Result<AskSent, AdminError> {
        let session = self.meshcore_session()?;
        let mut relays = along.relays;
        let end = relays.pop().ok_or(AdminError::UnknownNode)?;
        let along = TracePath {
            width: along.width,
            relays,
        };
        self.trace_along(&session, 0, &end, along).await
    }

    /// Sends a trace along the relays given to the node of that key, or of
    /// that start of one, and back the same way: each hash as a trace takes
    /// it, a three-byte one as its first two.
    async fn trace_along(
        &self,
        session: &Session,
        num: u32,
        key: &[u8],
        along: TracePath,
    ) -> Result<AskSent, AdminError> {
        let mode = if along.width >= 2 { 1 } else { 0 };
        let size = 1usize << mode;
        let relays: Vec<Vec<u8>> = along
            .relays
            .iter()
            .map(|h| h[..size.min(h.len())].to_vec())
            .collect();
        let hops: Vec<Vec<u8>> = relays
            .iter()
            .cloned()
            .chain([key[..size.min(key.len())].to_vec()])
            .chain(relays.iter().rev().cloned())
            .collect();
        if hops.len() > TRACE_HOPS || hops.iter().any(|h| h.len() != size) {
            return Err(AdminError::Refused("ILLEGAL_ARG".to_owned()));
        }
        self.send_trace(session, num, mode, hops.concat(), Some(hops))
            .await
    }

    /// Sends a trace along a path of hashes, a ping's or a traceroute's: kept
    /// for its answer as long as the radio expects it to take twice, at
    /// least [`PING_WAIT`], given up on then as [`Event::Unanswered`].
    async fn send_trace(
        &self,
        session: &Session,
        num: u32,
        mode: u8,
        path: Vec<u8>,
        hops: Option<Vec<Vec<u8>>>,
    ) -> Result<AskSent, AdminError> {
        let tag = ping_tag(num);
        let answer = session
            .client
            .ask_one(command::send_trace_path(tag, mode, &path), |r| {
                matches!(r, Response::MessageSent { .. })
            })
            .await;
        let timeout_ms = match answer {
            Ok(Response::MessageSent { timeout_ms, .. }) => timeout_ms,
            Ok(Response::Error(code)) => {
                return Err(AdminError::Refused(error_name(code).to_owned()));
            }
            Ok(_) => return Err(AdminError::Refused("UNEXPECTED".to_owned())),
            Err("the radio did not answer") => return Err(AdminError::NoAnswer),
            Err(_) => return Err(AdminError::NotConnected),
        };
        let key = tag.to_le_bytes();
        session
            .pinged
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, (num, std::time::Instant::now(), hops));
        // Given up on when twice as long as the radio expects has gone by,
        // and at least [`PING_WAIT`], if it has not come back by then.
        let wait = Duration::from_millis(u64::from(timeout_ms) * 2).max(PING_WAIT);
        let (pinged, mesh) = (Arc::clone(&session.pinged), self.clone());
        tokio::spawn(async move {
            tokio::time::sleep(wait).await;
            let lost = pinged
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&key)
                .is_some();
            if lost {
                mesh.update(|_| {
                    vec![Event::Unanswered {
                        request_id: tag,
                        from: num,
                    }]
                });
            }
        });
        Ok(AskSent { id: tag, wait })
    }

    /// Sends a login to a room or a repeater, with a password, empty for a
    /// guest or one the node knows already: on the path the radio knows, or
    /// flooded. Its answer, to wait for with [`LoginSent::answer`], and how
    /// long to: twice what the radio expects, at least [`LOGIN_WAIT`].
    pub async fn meshcore_login(&self, num: u32, password: &str) -> Result<LoginSent, AdminError> {
        let session = self.meshcore_session()?;
        let key = self.meshcore_key(&session, num)?;
        let mut prefix = [0u8; 6];
        prefix.copy_from_slice(&key[..6]);
        // The radio waits for one answer at a time: this one, until it comes.
        let waiting = Arc::clone(&session.waiting).lock_owned().await;
        let (tell, told) = tokio::sync::oneshot::channel();
        session
            .logins
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(prefix, tell);
        let answer = session
            .client
            .ask_one(command::send_login(&key, password), |r| {
                matches!(r, Response::MessageSent { .. })
            })
            .await;
        let failed = match answer {
            Ok(Response::MessageSent {
                timeout_ms, flood, ..
            }) => {
                return Ok(LoginSent {
                    flooded: flood,
                    wait: Duration::from_millis(u64::from(timeout_ms) * 2).max(LOGIN_WAIT),
                    told,
                    logins: Arc::clone(&session.logins),
                    _waiting: waiting,
                    prefix,
                });
            }
            Ok(Response::Error(code)) => AdminError::Refused(error_name(code).to_owned()),
            Ok(_) => AdminError::Refused("UNEXPECTED".to_owned()),
            Err("the radio did not answer") => AdminError::NoAnswer,
            Err(_) => AdminError::NotConnected,
        };
        session
            .logins
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&prefix);
        Err(failed)
    }

    /// Has the radio say who it is: to those it hears directly, or flooded
    /// to the whole mesh.
    pub async fn meshcore_advert(&self, flood: bool) -> Result<(), AdminError> {
        let session = self.meshcore_session()?;
        session.client.done(command::send_advert(flood)).await
    }

    /// Asks the repeaters, the sensors or both that the radio hears straight
    /// who they are, zero hop: each that answers comes as an
    /// [`Event::Discovered`] with the tag given back. A repeater answers
    /// four of these every two minutes at most, and none if hidden or not
    /// repeating. Firmware before 1.19 does not know it: `Unsupported`.
    pub async fn meshcore_discover_nodes(
        &self,
        repeaters: bool,
        sensors: bool,
    ) -> Result<u32, AdminError> {
        let session = self.meshcore_session()?;
        let filter = u8::from(repeaters) << 2 | u8::from(sensors) << 4;
        if filter == 0 {
            return Err(AdminError::Refused("ILLEGAL_ARG".to_owned()));
        }
        // A tag none other has: random, as the firmware's own.
        #[allow(clippy::cast_possible_truncation)]
        let tag = std::collections::hash_map::RandomState::new().hash_one(now()) as u32;
        {
            let mut sent = session
                .discoveries
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            sent.retain(|_, at| at.elapsed() < DISCOVERY_HEARD);
            sent.insert(tag, Instant::now());
        }
        match session
            .client
            .done(command::discover_nodes(filter, tag))
            .await
        {
            Err(AdminError::Refused(why)) if why == "UNSUPPORTED_CMD" => {
                Err(AdminError::Unsupported)
            }
            done => done.map(|()| tag),
        }
    }

    /// Puts the channels in the first slots in the order given, every one
    /// the radio has by its slot now, and empties the slots left; only
    /// those that change are written. The slots are read from the radio
    /// first, not taken as last read: an order that is not of every one it
    /// has, each once, is refused. Then reads them back, told as on
    /// syncing.
    pub async fn meshcore_reorder_channels(&self, order: &[u32]) -> Result<(), AdminError> {
        let session = self.meshcore_session()?;
        let slots = self
            .read(|state| state.meshcore_channels.as_ref().map(|c| c.slots))
            .ok_or(AdminError::NotConnected)?;
        let _changing = session.channels.lock().await;
        let now = session.client.channel_slots(slots).await?;
        let wanted = reordered(&now, order).ok_or_else(|| AdminError::Refused("order".into()))?;
        let mut result = Ok(());
        for (index, (had, channel)) in (0u8..).zip(now.iter().zip(wanted)) {
            if had.as_ref() == channel {
                continue;
            }
            let (name, secret) = channel.map_or(("", &[0; 16]), |(n, s)| (n.as_str(), s));
            result = session
                .client
                .done(command::set_channel(index, name, secret))
                .await;
            if result.is_err() {
                break;
            }
        }
        // Read back whatever came of it, all or part.
        let channels = session.client.channels(slots).await;
        self.update(|state| {
            put_channels(state, slots, channels);
            vec![Event::Synced]
        });
        result
    }

    /// Sets a channel in a slot, or empties it with no name; then reads the
    /// channels back, told as on syncing.
    pub async fn meshcore_set_channel(
        &self,
        index: u8,
        name: &str,
        secret: &[u8; 16],
    ) -> Result<(), AdminError> {
        let session = self.meshcore_session()?;
        let slots = self
            .read(|state| state.meshcore_channels.as_ref().map(|c| c.slots))
            .ok_or(AdminError::NotConnected)?;
        let _changing = session.channels.lock().await;
        session
            .client
            .done(command::set_channel(index, name, secret))
            .await?;
        let channels = session.client.channels(slots).await;
        self.update(|state| {
            put_channels(state, slots, channels);
            vec![Event::Synced]
        });
        Ok(())
    }

    /// Reads from the radio what a copy of it keeps: its private key, if
    /// its firmware lets it out; its settings, as last read; its channels
    /// and its favourite contacts, as it has them now.
    pub async fn meshcore_backup(&self) -> Result<Backup, AdminError> {
        let session = self.meshcore_session()?;
        // Neither its settings nor its channels changing meanwhile.
        let _changing = session.settings.lock().await;
        let _channels = session.channels.lock().await;
        let client = &session.client;
        let settings = self
            .read(|state| state.meshcore.clone())
            .ok_or(AdminError::NotConnected)?;
        let slots = self
            .read(|state| state.meshcore_channels.as_ref().map(|c| c.slots))
            .ok_or(AdminError::NotConnected)?;
        let private_key = match client
            .ask_one(command::export_private_key(), |r| {
                matches!(r, Response::PrivateKey(_) | Response::Disabled)
            })
            .await
        {
            Ok(Response::PrivateKey(key)) => Some(key),
            Ok(Response::Disabled) => None,
            Ok(Response::Error(code)) => {
                return Err(AdminError::Refused(error_name(code).to_owned()));
            }
            Ok(_) => return Err(AdminError::Refused("UNEXPECTED".to_owned())),
            Err("the radio did not answer") => return Err(AdminError::NoAnswer),
            Err(_) => return Err(AdminError::NotConnected),
        };
        let channels = client
            .channel_slots(slots)
            .await?
            .into_iter()
            .zip(0u8..)
            .filter_map(|(slot, index)| slot.map(|(name, secret)| (index, name, secret)))
            .collect();
        let (contacts, _) = client.contacts(0).await.map_err(|_| AdminError::NoAnswer)?;
        let favorites = contacts.into_iter().filter(|c| c.flags & 1 != 0).collect();
        Ok(Backup {
            private_key,
            settings,
            channels,
            favorites,
        })
    }

    /// Puts a copy back on the radio: its settings, each only if it
    /// changes; its channels, slot by slot, the slots the copy has none in
    /// emptied; its favourite contacts, as they were, added or written
    /// over; and, with `identity`, its private key last, after which it
    /// reboots, as it is another node now. A refusal stops there: what was
    /// put back before it stays.
    pub async fn meshcore_restore(
        &self,
        backup: &Backup,
        identity: bool,
    ) -> Result<(), AdminError> {
        let session = self.meshcore_session()?;
        if identity && backup.private_key.is_none() {
            return Err(AdminError::Refused("NO_KEY".to_owned()));
        }
        self.meshcore_change(&backup.settings).await?;
        let slots = self
            .read(|state| state.meshcore_channels.as_ref().map(|c| c.slots))
            .ok_or(AdminError::NotConnected)?;
        {
            let _changing = session.channels.lock().await;
            let now = session.client.channel_slots(slots).await?;
            let mut result = Ok(());
            for (index, had) in (0u8..).zip(&now) {
                let wanted = backup
                    .channels
                    .iter()
                    .find(|(at, _, _)| *at == index)
                    .map(|(_, name, secret)| (name.clone(), *secret));
                if *had == wanted {
                    continue;
                }
                let (name, secret) = wanted
                    .as_ref()
                    .map_or(("", &[0; 16]), |(n, s)| (n.as_str(), s));
                result = session
                    .client
                    .done(command::set_channel(index, name, secret))
                    .await;
                if result.is_err() {
                    break;
                }
            }
            let channels = session.client.channels(slots).await;
            self.update(|state| {
                put_channels(state, slots, channels);
                vec![Event::Synced]
            });
            result?;
        }
        for contact in &backup.favorites {
            session.client.done(command::add_contact(contact)).await?;
        }
        remember_keys(&session, &backup.favorites);
        self.update(|state| {
            backup
                .favorites
                .iter()
                .map(|contact| {
                    let fresh = node_from(contact);
                    // What was known of it before, where it is above all,
                    // stays.
                    let node = match state.nodes.get(&fresh.num) {
                        Some(known) => Node {
                            user: fresh.user,
                            favorite: fresh.favorite,
                            on_radio: Some(true),
                            ..known.clone()
                        },
                        None => fresh,
                    };
                    state.nodes.insert(node.num, node.clone());
                    Event::Node(node)
                })
                .collect()
        });
        if identity && let Some(key) = &backup.private_key {
            let _changing = session.settings.lock().await;
            match session
                .client
                .ask_one(command::import_private_key(key), |r| {
                    matches!(r, Response::Ok | Response::Disabled)
                })
                .await
            {
                Ok(Response::Ok) => {}
                Ok(Response::Disabled) => return Err(AdminError::Unsupported),
                Ok(Response::Error(code)) => {
                    return Err(AdminError::Refused(error_name(code).to_owned()));
                }
                Ok(_) => return Err(AdminError::Refused("UNEXPECTED".to_owned())),
                Err("the radio did not answer") => return Err(AdminError::NoAnswer),
                Err(_) => return Err(AdminError::NotConnected),
            }
            // Started again, it is met anew, as the node it is now.
            let _ = session
                .client
                .ask(command::reboot(), |_| false, Duration::from_secs(1))
                .await;
        }
        Ok(())
    }
}

/// Connects to the radio and keeps connected, for as long as the task runs.
pub(crate) async fn run(mesh: Mesh, transport: Transport) {
    let mut delay = RECONNECT_MIN;
    loop {
        mesh.set_link(LinkState::Connecting);
        match Client::connect(&transport).await {
            Ok((client, pushes)) => {
                tracing::info!(radio = %transport, "connected");
                let started = Instant::now();
                let why = session(&mesh, Arc::new(client), pushes).await;
                *mesh.meshcore.lock().unwrap_or_else(|e| e.into_inner()) = None;
                if started.elapsed() >= STABLE_SESSION {
                    delay = RECONNECT_MIN;
                }
                tracing::warn!(radio = %transport, retry_in = delay.as_secs(), "{why}, reconnecting");
            }
            Err(error) => {
                tracing::warn!(radio = %transport, %error, retry_in = delay.as_secs(), "cannot connect");
            }
        }
        mesh.set_link(LinkState::Disconnected);
        tokio::time::sleep(delay).await;
        delay = (delay * 2).min(RECONNECT_MAX);
    }
}

/// One connection, from saying who we are until it drops. Returns why it
/// ended.
async fn session(
    mesh: &Mesh,
    client: Arc<Client>,
    mut pushes: mpsc::UnboundedReceiver<Response>,
) -> &'static str {
    mesh.set_link(LinkState::Syncing);
    let me = match client.start().await {
        Ok(me) => me,
        Err(why) => return why,
    };
    let device = client.device().await;
    let clock = client.keep_time().await;
    mesh.update(|state| state.clock_said(clock, now()));
    let extras = client.extras().await;
    let settings = Settings::from(&me, device.as_ref(), extras);
    let mut local = LocalNode {
        num: num_of(&me.public_key),
        firmware_version: device.as_ref().and_then(|d| match (&d.version, &d.build) {
            (Some(version), Some(build)) => Some(format!("{version} ({build})")),
            (version, _) => version.clone(),
        }),
        hw_model: device.as_ref().and_then(|d| d.model.clone()),
        role: Some(role_name(me.kind)),
        region: None,
        modem_preset: None,
        // MeshCore counts no hops as Meshtastic does.
        hop_limit: None,
    };
    describe(&mut local, &settings);
    let slots = device
        .as_ref()
        .and_then(|d| d.max_channels)
        .unwrap_or(CHANNELS_DEFAULT);

    let (contacts, mut last_change) = match client.contacts(0).await {
        Ok(read) => read,
        Err(why) => return why,
    };
    let channels = client.channels(slots).await;
    let session = Session {
        client: Arc::clone(&client),
        keys: Arc::default(),
        pending: Arc::default(),
        paths: Arc::default(),
        asked: Arc::default(),
        waiting: Arc::default(),
        pinged: Arc::default(),
        sending: Arc::default(),
        channels: Arc::default(),
        settings: Arc::default(),
        heard: Arc::default(),
        adverts: Arc::default(),
        logins: Arc::default(),
        pushes: Arc::default(),
        remote: Arc::default(),
        remote_turn: Arc::default(),
        remote_tag: Arc::default(),
        discoveries: Arc::default(),
        found: Arc::default(),
        path_returns: Arc::default(),
    };
    let me_node = Node {
        last_heard: Some(now()),
        hops_away: Some(0),
        route: None,
        ..node_from(&Contact {
            public_key: me.public_key,
            kind: me.kind,
            flags: 0,
            path_len: 0,
            path: Vec::new(),
            name: me.name.clone(),
            last_advert: now(),
            lat: me.lat,
            lon: me.lon,
            last_modified: now(),
        })
    };
    remember_keys(&session, &contacts);
    mesh.update(|state| {
        state.local = Some(local);
        state.meshcore = Some(settings);
        put_channels(state, slots, channels);
        // Nodes heard so far are kept, as with Meshtastic; these join them.
        for node in contacts.iter().map(node_from).chain([me_node]) {
            state.named.insert(node.num);
            put_contact(state, node);
        }
        Vec::new()
    });
    *mesh.meshcore.lock().unwrap_or_else(|e| e.into_inner()) = Some(session.clone());

    // Whatever arrived while nobody was connected: announced once, to nobody.
    if let Err(why) = drain(mesh, &client, &session).await {
        return why;
    }
    let nodes = mesh.read(|s| s.nodes.len());
    tracing::info!(nodes, "in sync with the radio");
    mesh.set_link(LinkState::Ready);

    let mut contacts_due: Option<Instant> = None;
    let mut reread = tokio::time::interval_at(Instant::now() + REREAD_INTERVAL, REREAD_INTERVAL);
    loop {
        let settle = async {
            match contacts_due {
                Some(at) => tokio::time::sleep_until(at).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            push = pushes.recv() => match push {
                None => return "the link closed",
                Some(Response::MessagesWaiting) => {
                    if let Err(why) = drain(mesh, &client, &session).await {
                        return why;
                    }
                }
                Some(Response::Advert | Response::PathUpdate) => {
                    contacts_due.get_or_insert(Instant::now() + CONTACTS_SETTLE);
                }
                // Heard advertising, but not kept by the radio: contacts
                // added by hand, or not of its kind, or too far, or the list
                // full. Known here, to be added from its page.
                Some(Response::NewContact(contact)) => {
                    remember_keys(&session, std::slice::from_ref(&contact));
                    let node = Node {
                        on_radio: Some(false),
                        ..node_from(&contact)
                    };
                    mesh.update(|state| vec![Event::Node(put_contact(state, node))]);
                }
                // The radio full, and a new one in the place of another:
                // that one no longer on it, still known here.
                Some(Response::ContactDeleted(key)) => {
                    let num = num_of(&key);
                    mesh.update(|state| match state.nodes.get_mut(&num) {
                        Some(node) => {
                            node.on_radio = Some(false);
                            vec![Event::Node(node.clone())]
                        }
                        None => Vec::new(),
                    });
                }
                Some(Response::ContactsFull) => mesh.update(|_| vec![Event::ContactsFull]),
                Some(Response::Ack(tag)) => acknowledged(mesh, &session, tag),
                Some(Response::LoggedIn(LoggedIn { prefix, access, .. })) => {
                    logged_in(&session, prefix, Some(access));
                }
                Some(Response::NotLoggedIn(prefix)) => logged_in(&session, prefix, None),
                Some(Response::TraceData { tag, snrs, last_snr, .. }) => {
                    traced(mesh, &session, tag, &snrs, last_snr);
                }
                Some(Response::BinaryResponse { tag, data }) => {
                    replied(mesh, &session, tag, &data);
                }
                Some(Response::PathDiscovery {
                    prefix,
                    there,
                    back,
                }) => discovered(mesh, &session, prefix, &there, &back),
                Some(Response::ControlData { snr, rssi, data }) => {
                    node_answered(mesh, &session, snr, rssi, &data);
                }
                Some(Response::RxLog { snr, rssi, raw }) => {
                    heard_raw(mesh, &session, snr, rssi, &raw);
                }
                Some(_) => {}
            },
            // Every contact again, now and then: those the radio no longer
            // has, as another client removed them, go out of its list here.
            _ = reread.tick() => {
                // Its clock too, set again if it fell behind.
                let clock = client.keep_time().await;
                mesh.update(|state| state.clock_said(clock, now()));
                match client.contacts(0).await {
                    Ok((all, latest)) => {
                        last_change = latest;
                        remember_keys(&session, &all);
                        mesh.update(|state| {
                            let me = state.local.as_ref().map(|l| l.num);
                            state.named = all
                                .iter()
                                .map(|c| num_of(&c.public_key))
                                .chain(me)
                                .collect();
                            for node in all.iter().map(node_from) {
                                put_contact(state, node);
                            }
                            state.read_through();
                            vec![Event::Synced]
                        });
                    }
                    Err(why) => tracing::debug!(why, "contacts not read again"),
                }
            }
            () = settle => {
                contacts_due = None;
                match client.contacts(last_change).await {
                    Ok((changed, latest)) => {
                        last_change = latest;
                        remember_keys(&session, &changed);
                        mesh.update(|state| {
                            changed
                                .iter()
                                .map(node_from)
                                .map(|node| Event::Node(put_contact(state, node)))
                                .collect()
                        });
                    }
                    Err(why) => tracing::debug!(why, "contacts not read again"),
                }
            }
        }
    }
}

/// A MeshCore radio's channels, as read: their names where every radio's
/// are, their secrets apart.
/// A channel in a slot: its name and its secret.
type SlotChannel = (String, [u8; 16]);

/// What each slot is to hold for the channels the radio has, `now`, to go
/// in `order`, each by its slot now, from the first slot on: none past
/// them. None if the order is not of every one it has, each once.
fn reordered<'a>(
    now: &'a [Option<SlotChannel>],
    order: &[u32],
) -> Option<Vec<Option<&'a SlotChannel>>> {
    let mut seen = std::collections::BTreeSet::new();
    let mut wanted = order
        .iter()
        .map(|slot| {
            seen.insert(*slot).then_some(())?;
            now.get(usize::try_from(*slot).ok()?)?.as_ref().map(Some)
        })
        .collect::<Option<Vec<_>>>()?;
    if wanted.len() != now.iter().flatten().count() {
        return None;
    }
    wanted.resize(now.len(), None);
    Some(wanted)
}

fn put_channels(state: &mut MeshState, slots: u8, channels: Vec<(u8, String, [u8; 16])>) {
    let mut secrets = std::collections::BTreeMap::new();
    state.channels = channels
        .into_iter()
        .map(|(index, name, secret)| {
            let index = u32::from(index);
            secrets.insert(index, secret);
            let role = if index == 0 { "PRIMARY" } else { "SECONDARY" };
            (
                index,
                Channel {
                    index,
                    name,
                    role: role.to_owned(),
                },
            )
        })
        .collect();
    state.meshcore_channels = Some(Channels { slots, secrets });
}

/// Asks for every queued message until there are none.
async fn drain(mesh: &Mesh, client: &Client, session: &Session) -> Result<(), &'static str> {
    while let Some(message) = client.next_message().await? {
        match message {
            // A node's console answering: no message, out of the chat.
            Response::ContactMessage(message) if message.text_type == 1 => {
                let from = num_of(&message.prefix);
                // The answer to a command that waits for it, by the prefix
                // it says back: to it alone.
                if let Some((tag, rest)) = prefixed(&message.text) {
                    let waiting = session
                        .remote
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .remove(&(from, tag));
                    if let Some(tell) = waiting {
                        let _ = tell.send(rest.to_owned());
                        continue;
                    }
                }
                mesh.update(|_| {
                    vec![Event::Console {
                        from,
                        text: message.text.clone(),
                        at: now(),
                        command: None,
                    }]
                });
            }
            // A contact's command for the radio's console, which the radio
            // passes on when it does not let it run them: ignored, as the
            // spam it is to anyone who did not let it.
            Response::ContactMessage(message) if message.text_type == 3 => {
                tracing::debug!("console command from a contact not let: ignored");
            }
            Response::ContactMessage(message) => {
                mesh.update(|state| direct(state, &message));
                let id = message_id(&message.prefix, message.timestamp, &message.text);
                matched_direct(mesh, session, message.prefix[0], id);
            }
            Response::ChannelMessage(message) => mesh.update(|state| channel(state, &message)),
            _ => {}
        }
    }
    Ok(())
}

/// A direct message acknowledged, by any of its tries: as delivered, by the
/// tag of its first, its other tries waited for no longer.
fn acknowledged(mesh: &Mesh, session: &Session, tag: [u8; 4]) {
    let found = {
        let mut pending = session.pending.lock().unwrap_or_else(|e| e.into_inner());
        let found = pending.remove(&tag);
        if let Some(found) = found {
            pending.retain(|_, p| p.id != found.id);
        }
        found
    };
    if let Some(Pending { to, id }) = found {
        mesh.update(|_| {
            vec![Event::Ack(Ack {
                packet_id: u32::from_le_bytes(id),
                from: to,
                error: None,
                way: AckWay::Air,
            })]
        });
    }
}

/// A direct message's first try, for those after it.
struct Tried {
    key: [u8; 32],
    stamp: u32,
    id: [u8; 4],
    estimate: Duration,
    flood: bool,
}

/// How long a try of a direct message waits for its acknowledgement, from
/// what the radio reckons, which has room in it already: a little more
/// before the next try, as MeshCore's Python library waits, a late one of
/// an earlier try counting all the same; after the last, twice, and five
/// seconds at least, as nothing waits for one after it, for a radio slow to
/// send it, its queue or the channel busy.
fn waited(estimate: Duration, last: bool) -> Duration {
    if last {
        estimate.max(Duration::from_secs(5)) * 2
    } else {
        estimate * 6 / 5
    }
}

/// A room logged in to again, along the path the radio knows: whether it
/// answered, the path standing; a wrong password is an answer too.
async fn relogin(mesh: &Mesh, room: u32, password: &str) -> bool {
    let answer = match mesh.meshcore_login(room, password).await {
        Ok(sent) => sent.answer().await,
        Err(error) => Err(error),
    };
    tracing::info!(
        node = room,
        ?answer,
        "a room unanswering logged in to again"
    );
    matches!(answer, Ok(_) | Err(AdminError::Refused(_)))
}

/// A request or a trace sent, its answer still to come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AskSent {
    /// The id it goes by, which its answer comes as a [`Event::Reply`]
    /// with.
    pub id: u32,
    /// How long it is waited for, from now: given up on then, as
    /// [`Event::Unanswered`], if it has not been answered.
    pub wait: Duration,
}

/// A login sent, its answer still to come.
pub struct LoginSent {
    /// Whether it went flooded, the radio knowing no path to the node.
    pub flooded: bool,
    /// How long to wait for it.
    pub wait: Duration,
    told: tokio::sync::oneshot::Receiver<Option<Access>>,
    logins: Arc<Mutex<HashMap<[u8; 6], LoginWait>>>,
    prefix: [u8; 6],
    /// The radio held waiting for this answer, let go as it comes or not.
    _waiting: tokio::sync::OwnedMutexGuard<()>,
}

impl LoginSent {
    /// What the node let in as; refused as `WRONG_PASSWORD`, and with no
    /// answer in time as [`AdminError::NoAnswer`], as a node that does not
    /// take a password says nothing.
    pub async fn answer(self) -> Result<Access, AdminError> {
        match tokio::time::timeout(self.wait, self.told).await {
            Ok(Ok(Some(access))) => Ok(access),
            Ok(Ok(None)) => Err(AdminError::Refused("WRONG_PASSWORD".to_owned())),
            Ok(Err(_)) => Err(AdminError::NotConnected),
            Err(_) => {
                self.logins
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&self.prefix);
                Err(AdminError::NoAnswer)
            }
        }
    }
}

/// What the radio said to having something forgotten: done, also when it
/// says it had no such thing. A splitter in between that keeps contacts of
/// its own may list what the radio no longer has, and what is gone is as
/// forgotten as it was meant to be.
/// A contact as the radio has it now, by its whole key; none if it has no
/// such contact.
async fn contact_now(session: &Session, key: &[u8; 32]) -> Result<Option<Contact>, AdminError> {
    match session
        .client
        .ask_one(command::get_contact(key), |r| {
            matches!(r, Response::Contact(_))
        })
        .await
    {
        Ok(Response::Contact(contact)) => Ok(Some(contact)),
        Ok(Response::Error(_)) => Ok(None),
        Ok(_) => Err(AdminError::Refused("UNEXPECTED".to_owned())),
        Err("the radio did not answer") => Err(AdminError::NoAnswer),
        Err(_) => Err(AdminError::NotConnected),
    }
}

fn forgotten(said: Result<(), AdminError>) -> Result<(), AdminError> {
    match said {
        Err(AdminError::Refused(why)) if why == "NOT_FOUND" => Ok(()),
        said => said,
    }
}

/// A login answered: to the one waiting for it, if any still is.
fn logged_in(session: &Session, prefix: [u8; 6], access: Option<Access>) {
    let waiting = session
        .logins
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&prefix);
    if let Some(waiting) = waiting {
        let _ = waiting.send(access);
    }
}

fn remember_keys(session: &Session, contacts: &[Contact]) {
    let mut keys = session.keys.lock().unwrap_or_else(|e| e.into_inner());
    let mut paths = session.paths.lock().unwrap_or_else(|e| e.into_inner());
    for contact in contacts {
        let num = num_of(&contact.public_key);
        keys.insert(num, contact.public_key);
        paths.insert(
            num,
            (contact.path_len.cast_unsigned(), contact.path.clone()),
        );
    }
}

/// A node's answer to a request, told if it was asked.
fn replied(mesh: &Mesh, session: &Session, tag: [u8; 4], data: &[u8]) {
    let asked = session
        .asked
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&tag);
    let Some(Asked {
        from,
        what,
        answered,
    }) = asked
    else {
        let pushed = session
            .pushes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&tag)
            .copied();
        if let Some(from) = pushed {
            pushed_telemetry(mesh, from, data);
        }
        return;
    };
    // The radio is free for the next request.
    if let Some(answered) = answered {
        let _ = answered.send(());
    }
    let room = mesh.read(|state| {
        state
            .nodes
            .get(&from)
            .and_then(|n| n.user.as_ref())
            .is_some_and(|u| u.role == "ROOM")
    });
    let Some(answer) = answer_of(what, data, room) else {
        tracing::debug!(from, ?what, "unreadable answer");
        return;
    };
    mesh.update(|state| {
        let mut events = Vec::new();
        // Its battery and its place, as its telemetry says, the node's too.
        if let crate::mesh::Answer::Telemetry(readings) = &answer
            && let Some(node) = state.nodes.get_mut(&from)
            && took_telemetry(node, readings)
        {
            events.push(Event::Node(node.clone()));
        }
        events.push(Event::Reply(crate::mesh::Reply {
            request_id: u32::from_le_bytes(tag),
            from,
            answer,
        }));
        events
    });
}

/// What a node sent of its own accord, as subscribed to: its clock, then
/// its readings, in Cayenne LPP. Its own battery's voltage is the node's.
fn pushed_telemetry(mesh: &Mesh, from: u32, data: &[u8]) {
    let Some(clock) = data.get(..4).and_then(|b| b.try_into().ok()) else {
        return;
    };
    let clock = u32::from_le_bytes(clock);
    let readings = answers::telemetry(data.get(4..).unwrap_or_default());
    tracing::debug!(from, readings = readings.len(), "telemetry pushed");
    mesh.update(|state| {
        let mut events = Vec::new();
        if let Some(node) = state.nodes.get_mut(&from)
            && took_telemetry(node, &readings)
        {
            events.push(Event::Node(node.clone()));
        }
        events.push(Event::Pushed {
            from,
            clock,
            readings,
        });
        events
    });
}

/// What a node's telemetry says of the node itself, on its own channel: its
/// battery's voltage, and where it is, as its GPS says. Whether either was
/// there to take.
fn took_telemetry(node: &mut crate::mesh::Node, readings: &[answers::Reading]) -> bool {
    let volts = own_voltage(readings);
    let place = own_place(readings);
    if let Some(volts) = volts {
        node.voltage = Some(volts);
    }
    if let Some(place) = place {
        node.position = Some(place);
    }
    volts.is_some() || place.is_some()
}

/// Where a node is among its readings: its GPS's, on its own channel; none
/// at zero, as a GPS with no fix says.
fn own_place(readings: &[answers::Reading]) -> Option<Position> {
    let reading = readings.iter().find(|r| r.channel == 1 && r.kind == 136)?;
    let [latitude, longitude, altitude] = reading.values[..] else {
        return None;
    };
    (latitude != 0.0 || longitude != 0.0).then(|| Position {
        latitude,
        longitude,
        // Metres, well within an i32.
        #[allow(clippy::cast_possible_truncation)]
        altitude: Some(altitude.round() as i32),
        radius: None,
        source: Some(crate::mesh::PositionSource::Internal),
    })
}

/// A node's own battery's voltage among its readings: on its own channel.
fn own_voltage(readings: &[answers::Reading]) -> Option<f32> {
    readings
        .iter()
        .find(|r| r.channel == 1 && r.kind == 116)
        .and_then(|r| r.values.first())
        // Hundredths of a volt: well within an f32.
        .map(|v| {
            #[allow(clippy::cast_possible_truncation)]
            let volts = *v as f32;
            volts
        })
}

/// A control packet heard: told if it is a node's answer to a discovery of
/// this radio's, sent lately. Those to others' come too, and are not ours.
fn node_answered(mesh: &Mesh, session: &Session, snr_back: f32, rssi: i8, data: &[u8]) {
    let Some(answer) = protocol::discovered(data) else {
        return;
    };
    let ours = session
        .discoveries
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&answer.tag)
        .is_some_and(|at| at.elapsed() < DISCOVERY_HEARD);
    if !ours {
        return;
    }
    let num = num_of(&answer.key);
    session
        .found
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(num, (answer.key, answer.kind));
    mesh.update(|state| {
        // Not the radio itself, as a repeater leaves itself out of its own.
        if state.local.as_ref().is_some_and(|me| me.num == num) {
            return Vec::new();
        }
        vec![Event::Discovered(crate::mesh::Discovered {
            tag: answer.tag,
            num,
            key: answer.key,
            role: role_name(answer.kind),
            snr_there: answer.snr,
            snr_back,
            rssi,
        })]
    });
}

/// The way to a node and back, as a path discovery found them: told as
/// the answer to the one asked of the node whose key starts so.
fn discovered(mesh: &Mesh, session: &Session, prefix: [u8; 6], there: &Path, back: &Path) {
    let keys = session
        .keys
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let mut asked = session.asked.lock().unwrap_or_else(|e| e.into_inner());
    let tag = asked
        .iter()
        .find(|(_, a)| {
            a.what == Asking::Route && keys.get(&a.from).is_some_and(|k| k[..6] == prefix)
        })
        .map(|(tag, _)| *tag);
    let Some(Asked { from, answered, .. }) = tag.and_then(|tag| asked.remove(&tag)) else {
        tracing::debug!(?prefix, "a route found that none asked for");
        return;
    };
    drop(asked);
    // The radio is free for the next request.
    if let Some(answered) = answered {
        let _ = answered.send(());
    }
    let hops = |(len, hashes): &Path| {
        hashes
            .chunks(usize::from(len >> 6) + 1)
            .map(<[u8]>::to_vec)
            .collect::<Vec<_>>()
    };
    mesh.update(|_| {
        vec![Event::Reply(crate::mesh::Reply {
            request_id: tag.map_or(0, u32::from_le_bytes),
            from,
            answer: crate::mesh::Answer::Route {
                there: hops(there),
                back: hops(back),
            },
        })]
    });
}

/// A ping's trace come back: how long it took, and how it was heard each
/// way.
fn traced(mesh: &Mesh, session: &Session, tag: [u8; 4], snrs: &[f32], last_snr: f32) {
    let pinged = session
        .pinged
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&tag);
    let Some((from, sent, hops)) = pinged else {
        return;
    };
    // A traceroute's: the hops it went along, and how each heard it.
    if let Some(hops) = hops {
        mesh.update(|_| {
            vec![Event::Traced {
                request_id: u32::from_le_bytes(tag),
                from,
                hops,
                snrs: snrs.to_vec(),
                last_snr,
            }]
        });
        return;
    }
    let round_trip_ms = u32::try_from(sent.elapsed().as_millis()).unwrap_or(u32::MAX);
    mesh.update(|_| {
        vec![Event::Reply(crate::mesh::Reply {
            request_id: u32::from_le_bytes(tag),
            from,
            answer: crate::mesh::Answer::Ping {
                round_trip_ms,
                snr_there: snrs.first().copied().unwrap_or(last_snr),
                snr_back: last_snr,
            },
        })]
    });
}

fn direct(state: &mut MeshState, message: &ContactMessage) -> Vec<Event> {
    let from = num_of(&message.prefix);
    let at = now();
    let mut events = Vec::new();
    if let Some(node) = state.nodes.get_mut(&from) {
        node.last_heard = Some(at);
        // Flooded, how far it came; come direct, by the route the radio
        // has, which it says nothing of: as far as that, kept.
        if message.path_len != NO_PATH {
            node.hops_away = hops(message.path_len);
        }
        if message.snr.is_some() {
            node.snr = message.snr;
        }
        events.push(Event::Node(node.clone()));
        // Heard, but what it says is not wanted.
        if node.ignored {
            return events;
        }
    }
    events.push(Event::Message(TextMessage {
        packet_id: message_id(&message.prefix, message.timestamp, &message.text),
        from,
        to: state.local.as_ref().map_or(0, |l| l.num),
        channel: 0,
        text: message.text.clone(),
        at,
        reply_id: None,
        sender_name: None,
        emoji: false,
        snr: message.snr,
        rssi: None,
        hops_away: hops(message.path_len),
        via_mqtt: false,
        sent_at: Some(message.timestamp),
        author: message.author.map(u32::from_be_bytes),
        position: None,
        request_id: None,
    }));
    events
}

fn channel(state: &mut MeshState, message: &ChannelMessage) -> Vec<Event> {
    let (name, text) = match split_sender(&message.text) {
        Some((name, body)) => (Some(name.to_owned()), body.to_owned()),
        None => (None, message.text.clone()),
    };
    // The name stands for a node only when exactly one contact has it.
    let from = name
        .as_deref()
        .and_then(|name| {
            let mut named = state
                .nodes
                .values()
                .filter(|n| n.user.as_ref().is_some_and(|u| u.long_name == name));
            match (named.next(), named.next()) {
                (Some(node), None) => Some(node.num),
                _ => None,
            }
        })
        .unwrap_or(0);
    // From one ignored, as far as its name tells: left out.
    if state.nodes.get(&from).is_some_and(|n| n.ignored) {
        return Vec::new();
    }
    vec![Event::Message(TextMessage {
        packet_id: message_id(&[message.channel], message.timestamp, &message.text),
        from,
        to: BROADCAST,
        channel: u32::from(message.channel),
        text,
        at: now(),
        reply_id: None,
        sender_name: name,
        emoji: false,
        snr: message.snr,
        rssi: None,
        hops_away: hops(message.path_len),
        via_mqtt: false,
        sent_at: Some(message.timestamp),
        author: None,
        position: None,
        request_id: None,
    })]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_contact_type_not_known_is_unknown() {
        assert_eq!(role_name(2), "REPEATER");
        assert_eq!(role_name(0), "UNKNOWN");
        assert_eq!(role_name(9), "UNKNOWN");
        assert_eq!(kind_of("UNKNOWN"), 1);
    }

    #[test]
    fn a_console_answer_is_told_by_the_prefix_it_says_back() {
        let mut last = 0;
        let first = remote_tag(&mut last);
        assert_eq!(&first, b"01");
        last = 36 * 36 - 1;
        assert_eq!(&remote_tag(&mut last), b"00");
        assert_eq!(prefixed("a1|> Tower"), Some((*b"a1", "> Tower")));
        assert_eq!(prefixed("01|"), Some((*b"01", "")));
        assert_eq!(prefixed("> Tower"), None);
        assert_eq!(prefixed("OK - rebooting"), None);
        assert_eq!(prefixed("a |x"), None);
    }

    #[test]
    fn what_only_the_console_takes_goes_by_its_lines_only_if_changed() {
        let now = Console {
            tx_delay: Some(500),
            direct_tx_delay: Some(300),
            cad: Some(false),
            interference: Some(0),
            agc_reset: Some(0),
            rx_gain: Some(true),
            gps_period: Some(0),
            gps_first_fix: Some(0),
            buzzer: None,
            adc_multiplier: Some(2_000),
            ble_name: Some("MeshCore-Casa".to_owned()),
        };
        assert!(now.commands(&now, true).is_empty());
        let wanted = Console {
            tx_delay: Some(1_250),
            direct_tx_delay: Some(0),
            cad: Some(true),
            interference: Some(14),
            agc_reset: Some(240),
            rx_gain: Some(false),
            gps_period: Some(600),
            gps_first_fix: Some(300),
            adc_multiplier: Some(1_875),
            ble_name: Some(String::new()),
            ..now.clone()
        };
        let lines = wanted.commands(&now, true);
        assert_eq!(
            lines
                .iter()
                .map(|(_, line)| line.as_str())
                .collect::<Vec<_>>(),
            [
                "set txdelay 1.25",
                "set direct.txdelay 0",
                "set cad on",
                "set int.thresh 14",
                "set agc.reset.interval 240",
                "set radio.rxgain off",
                "gps period 600",
                "gps firstfix 300",
                "set adc.multiplier 1.875",
                "set ble.name",
            ]
        );
        // Each with the setting it sets, as the API names it.
        assert_eq!(lines[0].0, "tx_delay");
        assert_eq!(lines[9].0, "bluetooth_name");
        // Its period would turn its GPS on.
        assert!(
            !wanted
                .commands(&now, false)
                .iter()
                .any(|(_, line)| line.starts_with("gps period"))
        );
    }

    #[test]
    fn the_console_says_its_numbers_as_it_prints_them() {
        assert_eq!(said("> 0.5"), Some("0.5"));
        assert_eq!(said("Error: unsupported"), None);
        assert_eq!(thousandths_said("0.5"), Some(500));
        assert_eq!(thousandths_said("2.000"), Some(2_000));
        assert_eq!(number_said::<u32>("0 (continuous)"), Some(0));
        assert_eq!(number_said::<u32>("600"), Some(600));
        assert_eq!(switch_said("on"), Some(true));
        assert_eq!(decimal(1_000), "1");
        assert_eq!(decimal(1_200), "1.2");
        assert_eq!(decimal(5), "0.005");
    }

    #[test]
    fn a_try_waits_a_little_more_than_reckoned_and_the_last_twice() {
        let reckoned = Duration::from_millis(6_000);
        assert_eq!(waited(reckoned, false), Duration::from_millis(7_200));
        assert_eq!(waited(reckoned, true), Duration::from_secs(12));
        // Five seconds at least before giving up, however quick it seemed.
        let quick = Duration::from_millis(1_500);
        assert_eq!(waited(quick, false), Duration::from_millis(1_800));
        assert_eq!(waited(quick, true), Duration::from_secs(10));
    }

    #[test]
    fn a_battery_is_as_full_as_its_voltage_says() {
        let lithium = |mv| battery_level(mv, Chemistry::Lithium);
        // No battery it can measure.
        assert_eq!(lithium(0), None);
        assert_eq!(lithium(1_999), None);
        // As the firmware's table: its tenths, and between them.
        assert_eq!(lithium(2_500), Some(0));
        assert_eq!(lithium(3_100), Some(0));
        assert_eq!(lithium(3_300), Some(10));
        assert_eq!(lithium(3_720), Some(50));
        assert_eq!(lithium(3_760), Some(55));
        assert_eq!(lithium(4_190), Some(100));
        assert_eq!(lithium(4_199), Some(100));
        // Charging, or on USB: on power, as Meshtastic says it.
        assert_eq!(lithium(4_200), Some(101));
        assert_eq!(lithium(5_000), Some(101));
    }

    #[test]
    fn a_lifepo4_battery_is_read_by_its_own_flat_curve() {
        let lifepo4 = |mv| battery_level(mv, Chemistry::Lifepo4);
        // What a lithium one would call nearly empty.
        assert_eq!(lifepo4(3_300), Some(60));
        assert_eq!(battery_level(3_300, Chemistry::Lithium), Some(10));
        assert_eq!(lifepo4(2_500), Some(0));
        assert_eq!(lifepo4(3_650), Some(100));
        assert_eq!(lifepo4(3_660), Some(101));
        assert_eq!(lifepo4(4_200), Some(101));
    }

    fn contact(key_start: u8, name: &str, kind: u8) -> Contact {
        let mut public_key = [0u8; 32];
        public_key[0] = key_start;
        Contact {
            public_key,
            kind,
            flags: 0,
            path_len: 2,
            path: vec![0x11, 0x22],
            name: name.into(),
            last_advert: 1_795_000_000,
            lat: 43_331_140,
            lon: -8_463_732,
            last_modified: 1,
        }
    }

    #[test]
    fn a_contact_read_again_keeps_how_far_its_adverts_come_from() {
        let mut state = MeshState::default();
        let contact = Contact {
            public_key: [0x41; 32],
            kind: 1,
            flags: 0,
            path_len: -1,
            path: Vec::new(),
            name: "Ana".into(),
            last_advert: 10,
            lat: 0,
            lon: 0,
            last_modified: 10,
        };
        let mut heard = node_from(&contact);
        heard.advert_hops = Some(2);
        put_contact(&mut state, heard);
        // Read again from the radio, which keeps nothing of it: still known.
        let again = put_contact(&mut state, node_from(&contact));
        assert_eq!(again.advert_hops, Some(2));
        assert_eq!(state.nodes[&again.num].advert_hops, Some(2));
    }

    #[test]
    fn a_contact_is_a_node() {
        let node = node_from(&contact(0x50, "Faro", 2));
        assert_eq!(node.num, 0x5000_0000);
        assert_eq!(node.id(), "!50000000");
        let user = node.user.unwrap();
        assert_eq!(user.long_name, "Faro");
        assert_eq!(user.role, "REPEATER");
        assert_eq!(node.hops_away, Some(2));
        let position = node.position.unwrap();
        assert!((position.latitude - 43.33114).abs() < 1e-9);
    }

    #[test]
    fn heard_is_by_the_radio_clock_and_never_ahead() {
        let mut heard = contact(1, "Faro", 1);
        heard.last_advert = 4_000_000_000;
        heard.last_modified = 1_795_000_000;
        assert_eq!(last_heard(&heard), Some(1_795_000_000));
        heard.last_modified = 4_000_000_000;
        assert!(last_heard(&heard).unwrap() <= now());
    }

    #[test]
    fn an_unknown_path_is_no_hops() {
        let mut far = contact(1, "Lejos", 1);
        far.path_len = -1;
        assert_eq!(node_from(&far).hops_away, None);
        assert_eq!(hops(NO_PATH), None);
    }

    #[test]
    fn what_is_not_there_is_as_forgotten() {
        assert_eq!(forgotten(Ok(())), Ok(()));
        assert_eq!(
            forgotten(Err(AdminError::Refused("NOT_FOUND".into()))),
            Ok(())
        );
        assert_eq!(
            forgotten(Err(AdminError::Refused("TABLE_FULL".into()))),
            Err(AdminError::Refused("TABLE_FULL".into()))
        );
        assert_eq!(
            forgotten(Err(AdminError::NoAnswer)),
            Err(AdminError::NoAnswer)
        );
    }

    #[test]
    fn regions_read_as_a_repeater_answers_them() {
        // As StaLocaia answered: its clock, then the names, padded.
        let mut data = 1_718_789_276u32.to_le_bytes().to_vec();
        data.extend(b"*,europe,#galicia,\0\0\0\0");
        assert_eq!(
            answer_of(Asking::Anonymous(anonymous::REGIONS), &data, false),
            Some(crate::mesh::Answer::Regions {
                names: vec!["europe".into(), "galicia".into()],
                unscoped: true,
                clock: Some(1_718_789_276),
            })
        );
        // None at all, and what was not asked.
        let none = 1u32.to_le_bytes();
        assert_eq!(
            answer_of(Asking::Anonymous(anonymous::REGIONS), &none, false),
            Some(crate::mesh::Answer::Regions {
                names: Vec::new(),
                unscoped: false,
                clock: Some(1),
            })
        );
        assert_eq!(answer_of(Asking::Anonymous(0x7f), &none, false), None);
        // Its owner, anonymously: after its clock, with no firmware.
        let mut anon = 1_700_000_000u32.to_le_bytes().to_vec();
        anon.extend(b"Torre\nAlguien");
        assert!(matches!(
            answer_of(Asking::Anonymous(anonymous::OWNER), &anon, false),
            Some(crate::mesh::Answer::Owner(o)) if o.name == "Torre" && o.owner == "Alguien" && o.firmware.is_empty()
        ));
        // Logged in: as asked, with nothing before.
        let owner = b"v1.18.0\nTorre\nAlguien";
        assert!(matches!(
            answer_of(Asking::LoggedIn(request::OWNER), owner, false),
            Some(crate::mesh::Answer::Owner(o)) if o.name == "Torre"
        ));
        assert_eq!(answer_of(Asking::LoggedIn(0x7f), owner, false), None);
        // Its access list: by the first six bytes of each key, and the bits.
        let listed = [
            0xc0, 0xc0, 0xc0, 0xc0, 1, 2, 3, 0x41, 0x48, 0x4f, 0x56, 5, 6, 0,
        ];
        assert_eq!(
            answer_of(Asking::LoggedIn(request::ACCESS_LIST), &listed, false),
            Some(crate::mesh::Answer::AccessList(vec![
                (0xc0c0_c0c0, [0xc0, 0xc0, 0xc0, 0xc0, 1, 2], 3),
                (0x4148_4f56, [0x41, 0x48, 0x4f, 0x56, 5, 6], 0)
            ]))
        );
    }

    #[test]
    fn a_subscription_says_how_long_and_where() {
        // Taken: an hour, two bytes kept, and the region it sends in.
        let taken = [0x10, 0x0e, 0, 0, b'g', b'a', b'l', b'i', b'c', b'i', b'a'];
        assert_eq!(
            answer_of(Asking::LoggedIn(request::SUBSCRIBE), &taken, false),
            Some(crate::mesh::Answer::Subscribed {
                seconds: 3600,
                scope: "galicia".to_owned()
            })
        );
        // Not: none, and nothing after.
        assert_eq!(
            answer_of(Asking::LoggedIn(request::SUBSCRIBE), &[0; 4], false),
            Some(crate::mesh::Answer::Subscribed {
                seconds: 0,
                scope: String::new()
            })
        );
        assert_eq!(
            answer_of(Asking::LoggedIn(request::UNSUBSCRIBE), &[0; 10], false),
            Some(crate::mesh::Answer::Unsubscribed)
        );
    }

    #[test]
    fn what_is_watched_goes_as_the_firmware_reads_it() {
        let both = Watched {
            voltage: Some(0.05),
            temperature: Some(1.5),
        };
        // Its own channel: hundredths of a volt, tenths of a degree.
        assert_eq!(both.lpp(), [1, 116, 0, 5, 1, 103, 0, 15]);
        let none = Watched::default();
        assert!(none.lpp().is_empty());
        // Never below none.
        let odd = Watched {
            voltage: None,
            temperature: Some(-3.0),
        };
        assert_eq!(odd.lpp(), [1, 103, 0, 0]);
    }

    #[test]
    fn what_a_contact_may_ask_for_sits_above_its_favourite() {
        // A favourite, allowed its battery and its sensors.
        assert_eq!(access_of(0b1011), TELEMETRY_BASE | TELEMETRY_ENVIRONMENT);
        // Allowed where it is alone: still a favourite, the top bits kept.
        assert_eq!(with_access(0b1000_1011, TELEMETRY_LOCATION), 0b1000_0101);
        assert_eq!(with_access(0, 0xff), 0b1_1110);
        // Its console allowed: the firmware's 0x10.
        assert_eq!(with_access(0b1, REMOTE_CLI), 0b1_0001);
        assert_eq!(access_of(0b1_0000), REMOTE_CLI);
    }

    #[test]
    fn a_nodes_own_voltage_is_on_its_own_channel() {
        let readings = answers::telemetry(&[2, 116, 0x01, 0x90, 1, 116, 0x01, 0x9a]);
        assert_eq!(own_voltage(&readings), Some(4.1));
        assert_eq!(own_voltage(&readings[..1]), None);
    }

    #[test]
    fn a_nodes_place_in_its_telemetry_is_the_nodes() {
        // 43.3623, -8.4115, 52.5 m on its own channel; 0, 0 on another.
        let place = [1, 136, 0x06, 0x9d, 0xd7, 0xfe, 0xb7, 0x6d, 0x00, 0x14, 0x82];
        let none = [2, 136, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let mut node = node_from(&Contact {
            lat: 0,
            lon: 0,
            ..contact(7, "Monte", 2)
        });
        assert!(!took_telemetry(&mut node, &answers::telemetry(&none)));
        assert_eq!(node.position, None);
        assert!(took_telemetry(
            &mut node,
            &answers::telemetry(&[none, place].concat())
        ));
        let position = node.position.unwrap();
        assert!((position.latitude - 43.3623).abs() < 1e-9);
        assert!((position.longitude + 8.4115).abs() < 1e-9);
        assert_eq!(position.altitude, Some(53));
        assert_eq!(node.voltage, None);
        // No fix: where it was is kept.
        let no_fix = [1, 136, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        assert!(!took_telemetry(&mut node, &answers::telemetry(&no_fix)));
        assert!(node.position.is_some());
    }

    #[test]
    fn hops_leave_the_hash_size_out() {
        // Heard on a real radio: four hops of two-byte hashes.
        assert_eq!(hops(68), Some(4));
        assert_eq!(hops(10), Some(10));
        // Four-byte hashes set the top bit, which is not "unknown".
        let mut far = contact(1, "Lejos", 1);
        far.path_len = 0xc3u8.cast_signed();
        assert_eq!(node_from(&far).hops_away, Some(3));
    }

    #[test]
    fn a_text_is_as_long_as_the_firmware_sends_it() {
        assert_eq!(text_bytes(None), 160);
        // On a channel, after the radio's name and ": ", in bytes.
        assert_eq!(text_bytes(Some("Arbitrary")), 149);
        assert_eq!(text_bytes(Some("Óscar")), 152);
        assert_eq!(text_bytes(Some(&"x".repeat(200))), 0);
    }

    #[test]
    fn channels_are_reordered_from_the_slots_the_radio_has() {
        let channel = |name: &str, key: u8| Some((name.to_owned(), [key; 16]));
        // Public in 0, #test in 1, a slot empty, #galicia in 3, of five.
        let now = vec![
            channel("Public", 1),
            channel("#test", 2),
            None,
            channel("#galicia", 3),
            None,
        ];
        fn names(wanted: Vec<Option<&SlotChannel>>) -> Vec<&str> {
            wanted
                .into_iter()
                .map(|c| c.map_or("", |(name, _)| name.as_str()))
                .collect()
        }
        // #galicia up, to the second place: the gap closed, the rest empty.
        assert_eq!(
            names(reordered(&now, &[0, 3, 1]).unwrap()),
            ["Public", "#galicia", "#test", "", ""],
        );
        // An order told from slots the radio no longer has, as one taken
        // from a list shown before the last move was written, is refused,
        // as is one twice, or short of one.
        assert!(reordered(&now, &[0, 2, 1]).is_none());
        assert!(reordered(&now, &[0, 3, 3]).is_none());
        assert!(reordered(&now, &[0, 3]).is_none());
        assert!(reordered(&now, &[0, 3, 1, 9]).is_none());
    }

    #[test]
    fn a_route_is_written_as_the_firmware_reads_it() {
        // Two hops of two-byte hashes, as read from the radio.
        let mut far = contact(1, "Lejos", 1);
        far.path_len = 0x42u8.cast_signed();
        far.path = vec![0xa3, 0xf2, 0x7f, 0x01];
        let route = node_from(&far).route.unwrap();
        assert_eq!(route.hash_size, 2);
        assert_eq!(
            route.hops().collect::<Vec<_>>(),
            [[0xa3, 0xf2], [0x7f, 0x01]]
        );
        assert_eq!(route_len(&route), Some(0x42));
        // None known, none; straight to it, no hops, of whatever size.
        far.path_len = -1;
        assert_eq!(node_from(&far).route, None);
        let direct = ContactPath {
            hash_size: 1,
            path: Vec::new(),
        };
        assert_eq!(route_len(&direct), Some(0));
        // Three-byte hashes, as many as fit: 21 hops, 63 bytes.
        let long = ContactPath {
            hash_size: 3,
            path: vec![1; 63],
        };
        assert_eq!(route_len(&long), Some(0x80 | 21));
        // Not one: a fourth byte is reserved, more than 64 bytes, a part.
        for (hash_size, bytes) in [(4, 4), (0, 0), (1, 65), (2, 3)] {
            let wrong = ContactPath {
                hash_size,
                path: vec![1; bytes],
            };
            assert_eq!(route_len(&wrong), None, "{hash_size} {bytes}");
        }
    }

    #[test]
    fn the_sender_is_read_from_the_text() {
        assert_eq!(
            split_sender("ALICE: hola: qué tal"),
            Some(("ALICE", "hola: qué tal"))
        );
        assert_eq!(split_sender("https://example.org"), None);
        assert_eq!(split_sender("sin nombre"), None);
    }

    fn channel_message(text: &str) -> ChannelMessage {
        ChannelMessage {
            channel: 1,
            path_len: 3,
            text_type: 0,
            timestamp: 42,
            text: text.into(),
            snr: Some(4.5),
        }
    }

    #[test]
    fn a_channel_message_names_its_sender_and_finds_them() {
        let mut state = MeshState::default();
        let faro = node_from(&contact(0x50, "Faro", 1));
        state.nodes.insert(faro.num, faro);
        let events = channel(&mut state, &channel_message("Faro: buenas"));
        let [Event::Message(message)] = events.as_slice() else {
            panic!("a message");
        };
        assert_eq!(message.text, "buenas");
        assert_eq!(message.sender_name.as_deref(), Some("Faro"));
        assert_eq!(message.from, 0x5000_0000);
        assert_eq!(message.to, BROADCAST);
        assert_eq!(message.channel, 1);
        assert_eq!(message.hops_away, Some(3));
    }

    #[test]
    fn one_ignored_says_nothing_but_is_heard_and_stays_so() {
        let mut state = MeshState::default();
        let mut faro = node_from(&contact(0x50, "Faro", 1));
        faro.ignored = true;
        state.nodes.insert(faro.num, faro);
        assert!(channel(&mut state, &channel_message("Faro: buenas")).is_empty());
        let message = ContactMessage {
            prefix: [0x50, 0, 0, 0, 0, 0],
            path_len: NO_PATH,
            text_type: 0,
            timestamp: 42,
            text: "hola".into(),
            snr: Some(6.0),
            author: None,
        };
        let events = direct(&mut state, &message);
        assert!(matches!(events.as_slice(), [Event::Node(_)]));
        // Read again from the radio, which knows nothing of it: still so.
        let again = put_contact(&mut state, node_from(&contact(0x50, "Faro", 1)));
        assert!(again.ignored);
    }

    #[test]
    fn a_name_two_contacts_share_stands_for_neither() {
        let mut state = MeshState::default();
        for start in [1, 2] {
            let node = node_from(&contact(start, "Faro", 1));
            state.nodes.insert(node.num, node);
        }
        let events = channel(&mut state, &channel_message("Faro: buenas"));
        let [Event::Message(message)] = events.as_slice() else {
            panic!("a message");
        };
        assert_eq!(message.from, 0);
        assert_eq!(message.sender_name.as_deref(), Some("Faro"));
    }

    #[test]
    fn the_same_message_heard_twice_is_the_same() {
        let mut state = MeshState::default();
        let once = channel(&mut state, &channel_message("Faro: buenas"));
        let twice = channel(&mut state, &channel_message("Faro: buenas"));
        let id = |events: &[Event]| match events {
            [Event::Message(m)] => m.packet_id,
            _ => panic!("a message"),
        };
        assert_eq!(id(&once), id(&twice));
    }

    #[test]
    fn a_message_come_direct_leaves_the_route_to_its_sender() {
        let mut state = MeshState::default();
        // A room three hops away, by two-byte hashes, as found.
        let mut room = contact(0x47, "Sala", 3);
        room.path_len = 0x43u8.cast_signed();
        room.path = vec![0xa0, 0x05, 0x10, 0xe6, 0x3b, 0xd2];
        let room = node_from(&room);
        assert_eq!(room.hops_away, Some(3));
        state.nodes.insert(room.num, room);
        // Its post, come by that route: the radio says no path, as it says
        // of anything not flooded.
        let post = |path_len: u8| ContactMessage {
            prefix: [0x47, 0, 0, 0, 0, 0],
            path_len,
            text_type: 0,
            timestamp: 42,
            text: "Boas".into(),
            snr: Some(6.25),
            author: None,
        };
        direct(&mut state, &post(NO_PATH));
        let room = &state.nodes[&0x4700_0000];
        assert_eq!(room.hops_away, Some(3));
        assert!(room.route.is_some());
        // Flooded, it says how far it came.
        direct(&mut state, &post(2));
        assert_eq!(state.nodes[&0x4700_0000].hops_away, Some(2));
    }

    #[test]
    fn a_direct_message_comes_from_a_contact() {
        let mut state = MeshState {
            local: Some(LocalNode {
                num: 7,
                ..LocalNode::default()
            }),
            ..MeshState::default()
        };
        let faro = node_from(&contact(0x50, "Faro", 1));
        state.nodes.insert(faro.num, faro);
        let message = ContactMessage {
            prefix: [0x50, 0, 0, 0, 0, 0],
            path_len: NO_PATH,
            text_type: 0,
            timestamp: 42,
            text: "hola".into(),
            snr: Some(6.0),
            author: None,
        };
        let events = direct(&mut state, &message);
        assert!(matches!(&events[0], Event::Node(n) if n.snr == Some(6.0)));
        let Event::Message(message) = &events[1] else {
            panic!("a message");
        };
        assert_eq!(message.from, 0x5000_0000);
        assert_eq!(message.to, 7);
        assert_eq!(message.hops_away, None);
    }
}
