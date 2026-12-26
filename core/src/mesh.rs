// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! What meshctl knows about the radio and the mesh around it, and how each
//! message from the radio changes that.
//!
//! [`MeshState::apply`] is pure: it takes a `FromRadio` and the time, changes
//! the state and says what changed. Everything about connections and timing is
//! in [`crate::radio`].

use meshctl_proto::meshtastic::{
    self as pb, HardwareModel, PortNum, config, from_radio, mesh_packet, telemetry,
};
use prost::Message;
use std::collections::{BTreeMap, BTreeSet};

/// How the link to the radio is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LinkState {
    /// Not connected, and waiting to try again.
    #[default]
    Disconnected,
    /// Trying to connect.
    Connecting,
    /// Connected, and receiving the radio's configuration and node list.
    Syncing,
    /// Connected and up to date.
    Ready,
}

/// The radio meshctl is connected to.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LocalNode {
    pub num: u32,
    pub firmware_version: Option<String>,
    pub hw_model: Option<String>,
    pub role: Option<String>,
    pub region: Option<String>,
    pub modem_preset: Option<String>,
    /// How many hops what it sends goes at most, as its settings say: the
    /// firmware's 3 for none set.
    pub hop_limit: Option<u32>,
}

/// A channel configured on the radio. Its key is deliberately not here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Channel {
    pub index: u32,
    /// Empty for a primary channel that takes the modem preset's name.
    pub name: String,
    pub role: String,
}

/// Who a node says it is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct User {
    pub long_name: String,
    pub short_name: String,
    pub hw_model: String,
    pub role: String,
    /// Its public key, 32 bytes, as it sends it; empty when not known. What
    /// it is sent to itself goes encrypted to it, whatever the channel.
    pub public_key: Vec<u8>,
    /// Whether its owner is a licensed radio amateur: then it sends nothing
    /// encrypted, to itself either.
    pub licensed: bool,
    /// Whether it tells that nobody reads messages sent to it, as a
    /// repeater or a sensor of the mesh's own.
    pub unmessagable: bool,
}

/// Where a node says it is, in degrees and metres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Position {
    pub latitude: f64,
    pub longitude: f64,
    pub altitude: Option<i32>,
    /// How far, in metres, it may be from where the node is, when the node
    /// shares it rounded; none when it is exact or does not say.
    pub radius: Option<u32>,
    /// How the node came by it, when it says.
    pub source: Option<PositionSource>,
}

/// How a node came by its position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PositionSource {
    /// Set by hand, as a fixed position.
    Manual,
    /// From its own GPS.
    Internal,
    /// From a GPS outside it: a phone, say.
    External,
}

/// A MeshCore radio's route to a node: the repeaters a message to it goes
/// through, each by the start of its key, in order from the radio out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactPath {
    /// How many bytes of a repeater's key each hop is: 1, 2 or 3.
    pub hash_size: u8,
    /// The hops' hashes, one after another: none, straight to it.
    pub path: Vec<u8>,
}

impl ContactPath {
    /// Each hop's hash.
    pub fn hops(&self) -> impl Iterator<Item = &[u8]> {
        self.path.chunks(usize::from(self.hash_size.max(1)))
    }
}

/// A node of the mesh, as heard from the radio.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub num: u32,
    pub user: Option<User>,
    pub position: Option<Position>,
    /// When it was last heard, in seconds since the epoch.
    pub last_heard: Option<u32>,
    pub snr: Option<f32>,
    pub rssi: Option<i32>,
    pub hops_away: Option<u32>,
    /// On MeshCore, how many hops its latest advert came through, the fewest
    /// of its copies: how far it is heard from, not a way to it, which
    /// `hops_away` is. Kept by meshctl, as the radio keeps none of it.
    pub advert_hops: Option<u32>,
    /// On MeshCore, the route the radio keeps to it, which `hops_away`
    /// counts: none when it knows none, and floods to find one.
    pub route: Option<ContactPath>,
    pub via_mqtt: bool,
    pub favorite: bool,
    /// Whether nothing it sends is to be taken: on Meshtastic, the radio
    /// drops it; on MeshCore, whose radios know of no such thing, meshctl
    /// keeps the mark and leaves its messages out, direct or in a channel.
    pub ignored: bool,
    /// Whether the radio stays silent as it writes to it, its own buzzer or
    /// screen: only on Meshtastic.
    pub muted: bool,
    pub battery_level: Option<u32>,
    pub voltage: Option<f32>,
    /// How busy it hears the channel, as a percentage of the time.
    pub channel_utilization: Option<f32>,
    /// Whether the radio has it in its own list, or meshctl alone keeps it,
    /// as heard before: none until the radio has been read in full since
    /// meshctl started, as only then is it known.
    pub on_radio: Option<bool>,
    /// What it says of itself, as it last sent it: none when it never did,
    /// or said nothing.
    pub status: Option<String>,
    /// When it said it, in seconds since the epoch; none for the radio's
    /// own, which its settings say.
    pub status_at: Option<u32>,
}

impl Node {
    pub(crate) fn new(num: u32) -> Self {
        Self {
            num,
            user: None,
            position: None,
            last_heard: None,
            snr: None,
            rssi: None,
            hops_away: None,
            advert_hops: None,
            route: None,
            via_mqtt: false,
            favorite: false,
            ignored: false,
            muted: false,
            battery_level: None,
            voltage: None,
            channel_utilization: None,
            on_radio: None,
            status: None,
            status_at: None,
        }
    }

    /// The node's id, the way Meshtastic writes it: `!` and eight hex digits.
    pub fn id(&self) -> String {
        format!("!{:08x}", self.num)
    }
}

/// What changed, for whoever is following along.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Link(LinkState),
    /// The radio finished sending its configuration and node list: anything
    /// read before is out of date.
    Synced,
    Node(Node),
    /// The radio forgot a node, as asked: out of its node list.
    NodeRemoved(u32),
    /// A packet the radio heard, whatever it carries: what a log of the mesh
    /// keeps. What it means, a message or an answer, comes as its own event
    /// besides.
    Packet(Heard),
    /// A text message heard. Messages are not kept here: whoever wants them,
    /// keeps them.
    Message(TextMessage),
    /// A waypoint heard: new, changed, or deleted. Kept by whoever wants it,
    /// as messages.
    Waypoint(crate::waypoint::HeardWaypoint),
    /// The answer to a packet sent with want_ack: delivered, heard relayed,
    /// or given up on.
    Ack(Ack),
    /// The answer to a traceroute sent.
    Traceroute(TracerouteAnswer),
    /// The answer to an admin request, the radio's own or a node's asked
    /// over the mesh, with the session passkey that changing its settings
    /// takes. Taken by whoever asked; never broadcast.
    AdminAnswer {
        request_id: u32,
        from: u32,
        admin: Box<pb::AdminMessage>,
    },
    /// What a node answered a request with that comes as no packet, as
    /// MeshCore nodes answer.
    Reply(Reply),
    /// What a MeshCore repeater or sensor sent of its own accord, as asked
    /// to with a subscription: what its sensors read, and its clock as it
    /// sent it.
    Pushed {
        from: u32,
        clock: u32,
        readings: Vec<crate::meshcore::answers::Reading>,
    },
    /// A copy of a message heard, and the way it came.
    Route(Route),
    /// A packet a MeshCore radio heard, raw, as it logs every copy: for its
    /// live view.
    RawHeard(RawHeard),
    /// What a MeshCore node's console answered the radio, logged in to it as
    /// its admin: kept out of the chat, as it is no message.
    Console {
        from: u32,
        text: String,
        at: u32,
        /// The command it answers, when known: then an empty text is that
        /// it said nothing.
        command: Option<String>,
    },
    /// A request to a node given up on, as long as the radio expects its
    /// answer to take gone by with none: by its id, and the node asked.
    Unanswered {
        request_id: u32,
        from: u32,
    },
    /// A MeshCore traceroute come back, by its id: the hops it went along,
    /// there to the node traced and back, by their hashes; the SNR each one
    /// heard it at, and the SNR the radio heard it back at.
    Traced {
        request_id: u32,
        from: u32,
        hops: Vec<Vec<u8>>,
        snrs: Vec<f32>,
        last_snr: f32,
    },
    /// A node the radio hears straight answered a discovery it sent.
    Discovered(Discovered),
    /// A MeshCore radio heard a node it would add, and had no room for it:
    /// its list of contacts is full, and it may not overwrite one.
    ContactsFull,
    /// What a Meshtastic radio told its client of its own: why it would not
    /// send something, or how long until it can.
    Notice(Notice),
    /// A line of a Meshtastic radio's own log, as its API sends it with
    /// debug logs on: over serial, and by Bluetooth on a channel of its own.
    Log(LogRecord),
    /// How a Meshtastic radio took a packet its client sent, or, unasked,
    /// that its queue to the air has room again after it was full.
    Queue(QueueState),
    /// How meshctl links a Meshtastic radio to its MQTT broker, on its
    /// behalf, changed: none when it does not.
    MqttProxy(Option<MqttProxy>),
    /// What meshctl knows of the radio's clock changed: none once it is
    /// not connected.
    Clock(Option<RadioClock>),
    /// A MeshCore direct message that went along a path, by the id it was
    /// handed over with, tried again flooded: in the region the radio
    /// floods in.
    Flooded {
        packet_id: u32,
    },
}

/// How long after a Meshtastic radio is in sync its packets start to show
/// its clock, in seconds: what it kept for its client meanwhile comes dated
/// long ago.
pub const CLOCK_SETTLES: u32 = 30;
/// By how many seconds what is known of a clock has to change to be told
/// again: what a packet shows is off by its time on the way.
const CLOCK_TOLD: i64 = 5;

/// The radio's own clock, against the host's, as meshctl last knew it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RadioClock {
    /// How many seconds it is ahead of the host's, behind if negative; none
    /// when it knows no time at all.
    pub offset: Option<i64>,
    /// When it was known so, in seconds since the epoch.
    pub at: u32,
}

/// The link meshctl keeps to a Meshtastic radio's MQTT broker for it, when
/// the radio is set to reach MQTT through its client: what it publishes goes
/// through meshctl, and what comes from the broker back to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MqttProxy {
    /// The broker, as `host:port`.
    pub broker: String,
    pub state: MqttProxyState,
}

/// How the link to the broker is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MqttProxyState {
    Connecting,
    Connected,
    /// Failed, why, and tried again a while later.
    Failed(String),
    /// Failed as the broker's certificate was not trusted, why, and tried
    /// again a while later: it could be told not to check it.
    Untrusted(String),
}

/// A Meshtastic radio's QueueStatus: how it took a packet sent, as its
/// error number, 0 if queued, by the packet's id (0 when about none), and
/// the room left in its queue to the air.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueueState {
    pub res: i32,
    pub free: u32,
    pub maxlen: u32,
    pub packet_id: u32,
}

impl QueueState {
    /// What the firmware says of a packet its full queue to the air had no
    /// room for, dropped (its ERRNO_UNKNOWN): no routing error follows.
    pub const FULL: i32 = 32;

    /// Whether it says the packet was dropped for want of room.
    pub fn full(&self) -> bool {
        self.res == Self::FULL
    }
}

/// A Meshtastic radio's ClientNotification: what it says, its kind, by the
/// A line of a radio's own log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogRecord {
    /// As the protobufs name it: `CRITICAL`, `ERROR`, `WARNING`, `INFO`,
    /// `DEBUG`, `TRACE`; `UNSET` when it says none.
    pub level: String,
    /// The part of its firmware that said it, its thread.
    pub source: String,
    pub message: String,
    /// When, by its clock, in seconds since the epoch: 0 if it knows not.
    pub time: u32,
}

impl From<pb::LogRecord> for LogRecord {
    fn from(record: pb::LogRecord) -> Self {
        Self {
            level: pb::log_record::Level::try_from(record.level)
                .map_or("UNSET", |level| level.as_str_name())
                .to_owned(),
            source: record.source,
            message: record.message,
            time: record.time,
        }
    }
}

/// name the protobufs give it (`DUTY_CYCLE_LIMIT_EXCEEDED`; `UNSET` from
/// older firmware), how much it matters, and the packet it is about.
#[derive(Debug, Clone, PartialEq)]
pub struct Notice {
    pub kind: String,
    pub message: String,
    /// As the protobufs name a log record's level: `WARNING`, `ERROR`…
    pub level: String,
    /// The packet sent it is about, if any.
    pub reply_id: Option<u32>,
}

impl From<pb::ClientNotification> for Notice {
    fn from(told: pb::ClientNotification) -> Self {
        Self {
            kind: pb::client_notification::NotificationType::try_from(told.r#type)
                .map_or("UNSET", |kind| kind.as_str_name())
                .to_owned(),
            message: told.message,
            level: pb::log_record::Level::try_from(told.level)
                .map_or("UNSET", |level| level.as_str_name())
                .to_owned(),
            reply_id: told.reply_id,
        }
    }
}

/// A copy of a packet a MeshCore radio heard, raw: what names it whatever
/// way it came, how it came, and what could be read of it.
#[derive(Debug, Clone, PartialEq)]
pub struct RawHeard {
    /// What names the packet in all its copies: its type and payload,
    /// hashed.
    pub key: u64,
    pub payload_type: u8,
    /// 0 flooded with region codes, 1 flooded, 2 direct, 3 direct with
    /// region codes.
    pub route: u8,
    /// The region it went in, for those sent with one: its code, and what
    /// it was worked out from.
    pub region: Option<RegionCode>,
    /// The hashes of the repeaters it went through, as heard, each
    /// `hash_size` bytes: for a flood from its sender's side; for a trace,
    /// the SNR each hop heard it at instead.
    pub path: Vec<u8>,
    pub hash_size: u8,
    pub payload_len: usize,
    pub snr: f32,
    pub rssi: i32,
    /// When it was heard, in seconds since the epoch.
    pub at: u32,
    pub info: RawInfo,
}

/// What could be read of a packet heard raw, by its kind.
#[derive(Debug, Clone, PartialEq)]
pub enum RawInfo {
    /// A node's advert: who it is, by its number, and what it said.
    Advert {
        node: u32,
        kind: u8,
        name: Option<String>,
        position: Option<(f64, f64)>,
        timestamp: u32,
    },
    /// A channel's text, opened with its secret: on which slot, who wrote
    /// it as it says, and what.
    ChannelText {
        channel: u32,
        sender: Option<String>,
        text: String,
        timestamp: u32,
    },
    /// A channel's text the radio has no secret for: its channel's hash.
    Sealed { channel_hash: u8 },
    /// A message, request, answer or path between two nodes, sealed: by the
    /// hashes of whom it is to and from.
    Between { to: u8, from: u8 },
    /// A request with no login: to whom, by its hash, and from whom, by the
    /// number its key makes.
    Anonymous { to: u8, from: u32 },
    /// An acknowledgement: its checksum.
    Ack { code: u32 },
    /// A trace: its tag, and the path it goes along, each hop by a hash of
    /// `hash_size` bytes; the SNR each heard it at is its packet's path.
    Trace {
        tag: u32,
        hashes: Vec<u8>,
        hash_size: u8,
    },
    /// Anything else: only its kind and size.
    Other,
}

/// A copy of a message the radio heard, and the way it came: as MeshCore
/// radios log every one.
#[derive(Debug, Clone, PartialEq)]
pub struct Route {
    /// The message it is a copy of.
    pub packet_id: u32,
    /// The packet it is a copy of, by what it carries: a sender's tries at a
    /// direct message go each as a packet of its own, a packet's copies all
    /// alike.
    pub packet_key: u64,
    /// The hashes of the repeaters it went through, from its sender's side;
    /// none for one heard straight, or sent along a path.
    pub hops: Vec<Vec<u8>>,
    /// Whether it was flooded, its path built up as it went.
    pub flooded: bool,
    pub snr: f32,
    pub rssi: i32,
    /// When it was heard, in seconds since the epoch.
    pub at: u32,
    /// The region code it went with, and what it is the code of.
    pub region: Option<RegionCode>,
}

/// A packet's region code, with what it was worked out from: which region it
/// is, whoever knows the region's key can tell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegionCode {
    pub code: u16,
    pub payload_type: u8,
    pub payload: Vec<u8>,
}

/// The region a MeshCore message floods in, for it alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Scoped to a region, by its key.
    Region([u8; 16]),
    /// Scoped to none, whatever the radio's default.
    Unscoped,
}

/// A node's answer to a MeshCore discovery: who it is, and how well the
/// radio and it hear each other.
#[derive(Debug, Clone, PartialEq)]
pub struct Discovered {
    /// The discovery it answers, by its tag.
    pub tag: u32,
    pub num: u32,
    pub key: [u8; 32],
    /// Its role, as a node's: `REPEATER` or `SENSOR`.
    pub role: String,
    /// The SNR it heard the discovery at.
    pub snr_there: f32,
    /// The SNR and RSSI the radio heard its answer at.
    pub snr_back: f32,
    pub rssi: i8,
}

/// What a node answered a request with, by the id the request went by.
#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub request_id: u32,
    /// The node asked, which is who answered.
    pub from: u32,
    pub answer: Answer,
}

/// What a node answered.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    /// The regions a repeater repeats floods scoped to, by their names, and
    /// whether it repeats those scoped to none; with its clock.
    Regions {
        names: Vec<String>,
        unscoped: bool,
        clock: Option<u32>,
    },
    /// How a MeshCore repeater or room is doing.
    Status(crate::meshcore::answers::NodeStatus),
    /// What a MeshCore node's sensors read, its own among them.
    Telemetry(Vec<crate::meshcore::answers::Reading>),
    /// The nodes a MeshCore node hears straight, by their numbers, as far
    /// as the start of their keys tells: how many in all, and those told.
    Neighbours { total: u16, heard: Vec<Neighbour> },
    /// Who runs a MeshCore node, as it says.
    Owner(crate::meshcore::answers::Owner),
    /// A MeshCore repeater or sensor took a subscription to its telemetry,
    /// for so many seconds, and sends it in the region named; 0 seconds when
    /// it did not, as with no region to send it in.
    Subscribed { seconds: u16, scope: String },
    /// A MeshCore node stopped sending its telemetry of its own accord.
    Unsubscribed,
    /// Who may log in to a MeshCore node, as its admin is told: each by its
    /// number, as far as the start of its key tells, that start, the first
    /// six bytes, and the access list's bits it has.
    AccessList(Vec<(u32, [u8; 6], u8)>),
    /// A MeshCore node heard straight, pinged: how long there and back, in
    /// milliseconds, the SNR it heard the radio at, and the SNR the radio
    /// heard it back at.
    Ping {
        round_trip_ms: u32,
        snr_there: f32,
        snr_back: f32,
    },
    /// What a MeshCore sensor kept of its readings over the `seconds` asked:
    /// its clock as it answered, and the lowest, the highest and the mean
    /// of each.
    Series {
        seconds: u32,
        clock: u32,
        readings: Vec<crate::meshcore::answers::SeriesReading>,
    },
    /// The way to a MeshCore node and back, as a path discovery found them:
    /// each hop by its hash, from the radio's side there, from the node's
    /// back.
    Route {
        there: Vec<Vec<u8>>,
        back: Vec<Vec<u8>>,
    },
}

/// A node another hears straight: by its number, how long ago, and at what
/// SNR.
#[derive(Debug, Clone, PartialEq)]
pub struct Neighbour {
    pub node: u32,
    pub seconds_ago: u32,
    pub snr: f32,
}

/// What the firmware puts in a route for a hop it could not tell.
pub const UNKNOWN_HOP: u32 = 0xffff_ffff;

/// What a traced node answered: the route there and back, with the SNR each
/// hop was heard at, in dB, `None` where it could not be told.
#[derive(Debug, Clone, PartialEq)]
pub struct TracerouteAnswer {
    /// The id of the traceroute sent.
    pub request_id: u32,
    /// The node traced, which is who answered.
    pub from: u32,
    /// The relays on the way there, [`UNKNOWN_HOP`] for one not told.
    pub route: Vec<u32>,
    /// One for each hop there: to each relay, and to the node traced.
    pub snr_towards: Vec<Option<f32>>,
    /// The relays on the way back.
    pub route_back: Vec<u32>,
    /// One for each hop back; one more than relays when the answer was heard
    /// arriving home, which it was, since here it is.
    pub snr_back: Vec<Option<f32>>,
}

/// What the firmware puts for an SNR it could not tell: INT8_MIN.
const UNKNOWN_SNR: i32 = -128;

fn snrs(scaled: &[i32]) -> Vec<Option<f32>> {
    scaled
        .iter()
        // Scaled by four, which an i8 range fits in an f32 exactly.
        .map(|&s| (s != UNKNOWN_SNR).then_some(s as f32 / 4.0))
        .collect()
}

/// The node number that stands for everyone: what a channel message is sent to.
pub const BROADCAST: u32 = 0xffff_ffff;

/// A text message, as heard.
#[derive(Debug, Clone, PartialEq)]
pub struct TextMessage {
    /// The packet's id, which with `from` names it across the mesh.
    pub packet_id: u32,
    pub from: u32,
    /// [`BROADCAST`] for a channel message, a node for a direct one.
    pub to: u32,
    /// The channel's slot on the radio.
    pub channel: u32,
    pub text: String,
    /// When it was received, in seconds since the epoch.
    pub at: u32,
    /// The packet it answers, if any.
    pub reply_id: Option<u32>,
    /// Who sent it, by name, when that is all there is to go on: a MeshCore
    /// channel message carries no sender, only the name the sending client
    /// wrote into its text.
    pub sender_name: Option<String>,
    /// Whether it is a reaction (an emoji) to `reply_id` rather than a message.
    pub emoji: bool,
    pub snr: Option<f32>,
    pub rssi: Option<i32>,
    pub hops_away: Option<u32>,
    pub via_mqtt: bool,
    /// When its sender says it sent it, by its own clock: on MeshCore, where
    /// reactions name a message by it.
    pub sent_at: Option<u32>,
    /// Who wrote it, when that is not who sent it: a MeshCore room's post,
    /// which the room sends, by its author's node number.
    pub author: Option<u32>,
    /// Where its sender is, for a position sent to the radio rather than a
    /// text, which it then has none of.
    pub position: Option<Position>,
    /// The packet it answers, for a position: one of the radio's asking for
    /// the sender's.
    pub request_id: Option<u32>,
}

/// A packet as the radio heard it.
#[derive(Debug, Clone, PartialEq)]
pub struct Heard {
    /// The packet's id, which with `from` names it across the mesh.
    pub packet_id: u32,
    pub from: u32,
    /// [`BROADCAST`] for everyone.
    pub to: u32,
    /// The channel's slot on the radio that heard it.
    pub channel: u32,
    /// What it carries, as the protobufs number it; none when the radio could
    /// not decrypt it, and then `payload` is still encrypted.
    pub portnum: Option<i32>,
    pub payload: Vec<u8>,
    /// The packet it answers, for an answer.
    pub request_id: Option<u32>,
    /// The packet it replies to, for a message that does.
    pub reply_id: Option<u32>,
    /// Whether whoever sent it asked for an answer.
    pub want_response: bool,
    /// Whether it was encrypted to the radio's own key, not a channel's.
    pub pki: bool,
    /// When it was received, in seconds since the epoch.
    pub at: u32,
    pub snr: Option<f32>,
    pub rssi: Option<i32>,
    pub hop_limit: u32,
    /// How many hops it was sent with; 0 when the firmware that sent it is
    /// too old to say.
    pub hop_start: u32,
    /// The last byte of the node that relayed it last, when the firmware says.
    pub relay_node: Option<u32>,
    pub via_mqtt: bool,
}

impl Heard {
    fn from(packet: &pb::MeshPacket, now: u32) -> Self {
        let (portnum, payload, request_id, reply_id, want_response) = match &packet.payload_variant
        {
            Some(mesh_packet::PayloadVariant::Decoded(data)) => (
                Some(data.portnum),
                data.payload.clone(),
                (data.request_id != 0).then_some(data.request_id),
                (data.reply_id != 0).then_some(data.reply_id),
                data.want_response,
            ),
            Some(mesh_packet::PayloadVariant::Encrypted(bytes)) => {
                (None, bytes.clone(), None, None, false)
            }
            None => (None, Vec::new(), None, None, false),
        };
        let reception = !packet.via_mqtt;
        Self {
            packet_id: packet.id,
            from: packet.from,
            to: packet.to,
            channel: packet.channel,
            portnum,
            payload,
            request_id,
            reply_id,
            want_response,
            pki: packet.pki_encrypted,
            at: packet.rx_time.filter(|t| *t > 0).unwrap_or(now),
            snr: reception.then_some(packet.rx_snr).filter(|s| *s != 0.0),
            rssi: packet.rx_rssi.filter(|r| reception && *r != 0),
            hop_limit: packet.hop_limit,
            hop_start: packet.hop_start,
            relay_node: (packet.relay_node != 0).then_some(packet.relay_node),
            via_mqtt: packet.via_mqtt,
        }
    }
}

/// What became of a packet sent with want_ack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ack {
    /// The id of the packet sent.
    pub packet_id: u32,
    /// Who answered: the destination when it was delivered, the radio itself
    /// when it heard it relayed or gave up.
    pub from: u32,
    /// Why it failed, as the protobufs name it; none if it did not.
    pub error: Option<String>,
    /// How the radio heard it back.
    pub way: AckWay,
}

/// How a radio heard back of a packet it sent: a channel's copy got back
/// through MQTT or the network says someone got it, not that a radio did,
/// and the radio goes on sending it until one does or it gives up.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AckWay {
    /// By radio, or from the radio itself.
    #[default]
    Air,
    /// Its own copy, back from the MQTT broker.
    Mqtt,
    /// A copy heard on the network, by multicast UDP.
    Network,
}

impl AckWay {
    fn of(transport: i32) -> Self {
        use mesh_packet::TransportMechanism as T;
        match T::try_from(transport) {
            Ok(T::TransportMqtt) => Self::Mqtt,
            Ok(T::TransportMulticastUdp) => Self::Network,
            _ => Self::Air,
        }
    }
}

/// Everything known about the radio and the mesh.
#[derive(Debug, Clone, Default)]
pub struct MeshState {
    pub link: LinkState,
    /// When the link came to be as it is, in seconds since the epoch; none
    /// until it first changes.
    pub link_since: Option<u32>,
    pub local: Option<LocalNode>,
    pub channels: BTreeMap<u32, Channel>,
    pub nodes: BTreeMap<u32, Node>,
    /// The radio's own settings, as it sent them on syncing.
    pub settings: Settings,
    /// The nodes the radio names while it is read: those it has, once it is
    /// read in full.
    pub named: BTreeSet<u32>,
    /// Whether the radio is being read again, quietly, its link as it was:
    /// what changes is told once it has said it all.
    pub rereading: bool,
    /// A MeshCore radio's own settings, as it last said them; none for a
    /// Meshtastic one, whose are in `settings`.
    pub meshcore: Option<crate::meshcore::Settings>,
    /// A MeshCore radio's channels' slots and secrets, their names being in
    /// `channels`; none for a Meshtastic one.
    pub meshcore_channels: Option<crate::meshcore::Channels>,
    /// The room in a Meshtastic radio's queue to the air, as it last said
    /// it on being sent something; none until it says, and again once the
    /// link drops.
    pub queue_free: Option<u32>,
    /// What battery a MeshCore radio has, as its user said, to tell how full
    /// it is from its voltage.
    pub chemistry: crate::meshcore::Chemistry,
    /// The link meshctl keeps to a Meshtastic radio's MQTT broker for it;
    /// none while it keeps none.
    pub mqtt_proxy: Option<MqttProxy>,
    /// Whether that link takes the broker's certificate unchecked, over
    /// TLS, as its user asked: a broker of their own, its certificate
    /// signed by itself.
    pub mqtt_unchecked: bool,
    /// Its clock, as it last said or showed it; none until then, and again
    /// once the link drops.
    pub clock: Option<RadioClock>,
    /// From when a Meshtastic radio's packets show its clock, in seconds
    /// since the epoch: a while after it is in sync.
    pub clock_from: u32,
}

/// The radio's settings, whole and as the protobufs carry them: what changing
/// them starts from, so that whatever is not changed is sent back as it was.
///
/// They hold secrets (channel keys, the Wi-Fi password, the private key), and
/// live in memory only: nothing stores them, and nothing serves them as they
/// are.
#[derive(Clone, Default)]
pub struct Settings {
    pub owner: Option<pb::User>,
    pub config: pb::LocalConfig,
    /// Each module's configuration, by the name its part of `ModuleConfig`
    /// has in the protobufs (`mqtt`, `telemetry`…): whichever modules the
    /// radio's firmware has, these protobufs knowing them or not.
    pub modules: BTreeMap<String, pb::ModuleConfig>,
    pub channels: BTreeMap<u32, pb::Channel>,
    /// What the radio says it has: Wi-Fi, Bluetooth, Ethernet, the modules
    /// built in. `None` until it says.
    pub metadata: Option<pb::DeviceMetadata>,
}

impl std::fmt::Debug for Settings {
    // Never printed whole, secrets and all, into a log.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Settings")
            .field("owner", &self.owner.as_ref().map(|o| &o.long_name))
            .field("channels", &self.channels.len())
            .finish_non_exhaustive()
    }
}

impl Settings {
    /// Takes in one module's configuration.
    pub fn keep_module(&mut self, module: &pb::ModuleConfig) {
        let Some(descriptor) =
            meshctl_proto::descriptors().get_message_by_name("meshtastic.ModuleConfig")
        else {
            return;
        };
        let Ok(dynamic) =
            prost_reflect::DynamicMessage::decode(descriptor, module.encode_to_vec().as_slice())
        else {
            return;
        };
        // The one part that is set says which module it is.
        if let Some((field, _)) = dynamic.fields().next() {
            self.modules.insert(field.name().to_owned(), module.clone());
        }
    }

    /// Takes in one part of the configuration.
    pub fn keep(&mut self, config: &pb::Config) {
        use config::PayloadVariant as C;
        let local = &mut self.config;
        match config.payload_variant.clone() {
            Some(C::Device(c)) => local.device = Some(c),
            Some(C::Position(c)) => local.position = Some(c),
            Some(C::Power(c)) => local.power = Some(c),
            Some(C::Network(c)) => local.network = Some(c),
            Some(C::Display(c)) => local.display = Some(c),
            Some(C::Lora(c)) => local.lora = Some(c),
            Some(C::Bluetooth(c)) => local.bluetooth = Some(c),
            Some(C::Security(c)) => local.security = Some(c),
            _ => {}
        }
    }
}

/// What asks a node for one part of its settings, by the name the part has
/// in the protobufs, `config.device` or `module.mqtt`: their requests number
/// the parts as the protobufs do, one less. Its owner is `owner`, a channel
/// `channel.N`, what it has `metadata`.
pub fn settings_request(part: &str) -> Option<pb::admin_message::PayloadVariant> {
    use pb::admin_message::PayloadVariant as A;
    let number = |message: &str, name: &str| {
        meshctl_proto::descriptors()
            .get_message_by_name(message)?
            .get_field_by_name(name)
            .map(|f| (f.number() - 1) as i32)
    };
    match part.split_once('.') {
        Some(("config", name)) => number("meshtastic.Config", name).map(A::GetConfigRequest),
        Some(("module", name)) => {
            number("meshtastic.ModuleConfig", name).map(A::GetModuleConfigRequest)
        }
        // Asked for one more than its index, as zero says none.
        Some(("channel", index)) => index
            .parse::<u32>()
            .ok()
            .filter(|i| *i < 8)
            .map(|i| A::GetChannelRequest(i + 1)),
        _ => match part {
            "owner" => Some(A::GetOwnerRequest(true)),
            "metadata" => Some(A::GetDeviceMetadataRequest(true)),
            _ => None,
        },
    }
}

impl Settings {
    /// Takes in what a node answered a request for its settings with: a
    /// part of its configuration, a module's, a channel, its owner or what
    /// it has. False for anything else.
    pub fn keep_answer(&mut self, answer: &pb::AdminMessage) -> bool {
        use pb::admin_message::PayloadVariant as A;
        match &answer.payload_variant {
            Some(A::GetConfigResponse(config)) => self.keep(config),
            Some(A::GetModuleConfigResponse(module)) => self.keep_module(module),
            Some(A::GetChannelResponse(channel)) => {
                self.channels.insert(channel.index as u32, channel.clone());
            }
            Some(A::GetOwnerResponse(owner)) => self.owner = Some(owner.clone()),
            Some(A::GetDeviceMetadataResponse(metadata)) => self.metadata = Some(metadata.clone()),
            _ => return false,
        }
        true
    }
}

/// A status as a node says it: none for nothing at all.
pub fn status_of(status: &str) -> Option<String> {
    let status = status.trim();
    (!status.is_empty()).then(|| status.to_owned())
}

impl MeshState {
    /// The link as it goes to `link`, and which nodes the radio has once it
    /// has said them all: until then, as known before.
    pub(crate) fn link_to(&mut self, link: LinkState) {
        // A reading again is over, whatever the link does: a sync reads it
        // all anyway.
        self.rereading = false;
        if link != LinkState::Ready {
            self.queue_free = None;
        }
        match link {
            LinkState::Syncing => self.named.clear(),
            LinkState::Ready if self.link == LinkState::Syncing => self.read_through(),
            _ => {}
        }
        self.link = link;
    }

    /// What a Meshtastic radio's packet, taken at `now`, shows of its
    /// clock: the time it dated it by as it had it, none if it knows none.
    /// Nothing until a while after it is in sync.
    pub(crate) fn clock_shown(&mut self, dated: Option<u32>, now: u32) -> Vec<Event> {
        if self.link != LinkState::Ready || now < self.clock_from {
            return Vec::new();
        }
        let shown = dated
            .filter(|t| *t > 0)
            .map(|t| i64::from(t) - i64::from(now));
        self.know_clock(shown, now)
    }

    /// The radio's clock known to be `offset` off the host's at `now`: told
    /// when it changed by more than what it takes a packet to arrive.
    pub(crate) fn know_clock(&mut self, offset: Option<i64>, now: u32) -> Vec<Event> {
        let changed = match self.clock.map(|c| c.offset) {
            Some(Some(before)) => offset.is_none_or(|offset| (offset - before).abs() >= CLOCK_TOLD),
            Some(None) => offset.is_some(),
            None => true,
        };
        let clock = RadioClock { offset, at: now };
        self.clock = Some(clock);
        if changed {
            vec![Event::Clock(Some(clock))]
        } else {
            Vec::new()
        }
    }

    /// Its clock set to the host's at `now`: what was shown before, gone.
    pub(crate) fn clock_set(&mut self, now: u32) -> Vec<Event> {
        self.clock = None;
        self.know_clock(Some(0), now)
    }

    /// What a MeshCore radio said of its clock, asked at `now`: nothing if
    /// it did not answer.
    pub(crate) fn clock_said(&mut self, offset: Option<i64>, now: u32) -> Vec<Event> {
        match offset {
            Some(offset) => self.know_clock(Some(offset), now),
            None => Vec::new(),
        }
    }

    /// Whether the radio is saying all it has: on connecting, or read again.
    fn reading(&self) -> bool {
        self.link == LinkState::Syncing || self.rereading
    }

    /// Which nodes the radio has, now that it has named them all.
    pub(crate) fn read_through(&mut self) {
        let named = std::mem::take(&mut self.named);
        for node in self.nodes.values_mut() {
            node.on_radio = Some(named.contains(&node.num));
        }
    }

    /// The radio about to be read again, its link as it is.
    pub(crate) fn reread(&mut self) {
        self.rereading = true;
        self.named.clear();
    }

    /// Read again in full: what changed, told all at once, as on syncing.
    pub(crate) fn reread_done(&mut self) -> Vec<Event> {
        if !self.rereading {
            return Vec::new();
        }
        self.rereading = false;
        self.read_through();
        vec![Event::Synced]
    }

    /// Not read again in full: as it was known.
    pub(crate) fn reread_failed(&mut self) {
        self.rereading = false;
        self.named.clear();
    }

    /// Takes in a message from the radio received at `now` (seconds since the
    /// epoch) and returns what changed.
    ///
    /// While syncing, nodes change without an event each: the radio sends its
    /// whole list at once, and [`Event::Synced`] at the end says it all.
    pub fn apply(&mut self, message: pb::FromRadio, now: u32) -> Vec<Event> {
        use from_radio::PayloadVariant as V;

        let quiet = self.reading();
        let changed = match message.payload_variant {
            Some(V::MyInfo(info)) => {
                // Another node behind the same radio, as when its owner swaps
                // hardware: its description and channels are its own, but the
                // nodes heard so far are still the mesh around, and are kept.
                if self
                    .local
                    .as_ref()
                    .is_some_and(|l| l.num != info.my_node_num)
                {
                    self.local = None;
                    self.channels.clear();
                    self.settings = Settings::default();
                }
                self.local.get_or_insert_with(LocalNode::default).num = info.my_node_num;
                None
            }
            Some(V::Metadata(metadata)) => {
                let local = self.local.get_or_insert_with(LocalNode::default);
                local.firmware_version = Some(metadata.firmware_version.clone());
                local.hw_model = Some(hw_model_name(metadata.hw_model));
                self.settings.metadata = Some(metadata);
                None
            }
            Some(V::Config(config)) => {
                self.settings.keep(&config);
                let local = self.local.get_or_insert_with(LocalNode::default);
                match config.payload_variant {
                    Some(config::PayloadVariant::Device(device)) => {
                        local.role = Some(role_name(device.role));
                    }
                    Some(config::PayloadVariant::Lora(lora)) => {
                        local.hop_limit = Some(if lora.hop_limit == 0 {
                            3
                        } else {
                            lora.hop_limit
                        });
                        local.region = Some(enum_name(lora.region, |v| {
                            config::lo_ra_config::RegionCode::try_from(v)
                                .ok()
                                .map(|c| c.as_str_name())
                        }));
                        local.modem_preset = lora.use_preset.then(|| {
                            enum_name(lora.modem_preset, |v| {
                                config::lo_ra_config::ModemPreset::try_from(v)
                                    .ok()
                                    .map(|p| p.as_str_name())
                            })
                        });
                    }
                    _ => {}
                }
                None
            }
            Some(V::ModuleConfig(module)) => {
                self.settings.keep_module(&module);
                // The radio's own status, as its settings have it.
                match (&module.payload_variant, &self.local) {
                    (
                        Some(pb::module_config::PayloadVariant::Statusmessage(status)),
                        Some(local),
                    ) => self.nodes.get_mut(&local.num).map(|node| {
                        node.status = status_of(&status.node_status);
                        node.status_at = None;
                        node.clone()
                    }),
                    _ => None,
                }
            }
            Some(V::Channel(channel)) => {
                let index = u32::try_from(channel.index).unwrap_or_default();
                let role = enum_name(channel.role, |v| {
                    pb::channel::Role::try_from(v).ok().map(|r| r.as_str_name())
                });
                self.settings.channels.insert(index, channel.clone());
                self.channels.insert(
                    index,
                    Channel {
                        index,
                        name: channel.settings.map(|s| s.name).unwrap_or_default(),
                        role,
                    },
                );
                None
            }
            Some(V::NodeInfo(info)) => {
                if self.local.as_ref().is_some_and(|l| l.num == info.num) {
                    self.settings.owner.clone_from(&info.user);
                }
                Some(self.node_info(info))
            }
            Some(V::Packet(packet)) => {
                // What the packet says counts even while syncing: a radio, or a
                // tasticsplitter, replays the messages a client missed then.
                let heard = Event::Packet(Heard::from(&packet, now));
                let said = said(&packet, now);
                let clock = self.clock_shown(packet.rx_time, now);
                let node = self.packet(packet, now);
                let mut events = vec![heard];
                events.extend(clock);
                if !quiet {
                    events.push(Event::Node(node));
                }
                events.extend(said);
                return events;
            }
            Some(V::ClientNotification(told)) => {
                return vec![Event::Notice(Notice::from(told))];
            }
            Some(V::LogRecord(record)) => {
                return vec![Event::Log(LogRecord::from(record))];
            }
            Some(V::QueueStatus(status)) => {
                self.queue_free = Some(status.free);
                return vec![Event::Queue(QueueState {
                    res: status.res,
                    free: status.free,
                    maxlen: status.maxlen,
                    packet_id: status.mesh_packet_id,
                })];
            }
            _ => None,
        };

        match changed {
            Some(node) if !quiet => vec![Event::Node(node)],
            _ => Vec::new(),
        }
    }

    fn node_info(&mut self, info: pb::NodeInfo) -> Node {
        let syncing = self.reading();
        let node = self
            .nodes
            .entry(info.num)
            .or_insert_with(|| Node::new(info.num));
        // In the radio's list, as it says.
        if syncing {
            self.named.insert(info.num);
        } else {
            node.on_radio = Some(true);
        }
        if let Some(user) = info.user {
            node.user = Some(user_from(user));
        }
        if let Some(position) = info.position.and_then(position_from) {
            node.position = Some(position);
        }
        if let Some(metrics) = info.device_metrics {
            node.battery_level = metrics.battery_level.or(node.battery_level);
            node.voltage = metrics.voltage.or(node.voltage);
            node.channel_utilization = metrics.channel_utilization.or(node.channel_utilization);
        }
        node.last_heard = (info.last_heard > 0).then_some(info.last_heard);
        node.snr = (info.snr != 0.0).then_some(info.snr);
        node.hops_away = info.hops_away;
        node.via_mqtt = info.via_mqtt;
        node.favorite = info.is_favorite;
        node.ignored = info.is_ignored;
        node.muted = info.is_muted;
        node.clone()
    }

    fn packet(&mut self, packet: pb::MeshPacket, now: u32) -> Node {
        let ours = self.local.as_ref().is_some_and(|l| l.num == packet.from);
        let syncing = self.reading();
        let node = self
            .nodes
            .entry(packet.from)
            .or_insert_with(|| Node::new(packet.from));
        // Heard, the radio keeps it in its list too.
        if syncing {
            self.named.insert(packet.from);
        } else {
            node.on_radio = Some(true);
        }

        node.last_heard = Some(packet.rx_time.filter(|t| *t > 0).unwrap_or(now));
        node.via_mqtt = packet.via_mqtt;
        // Over MQTT there is no radio reception to speak of, nor hops counted,
        // and what the radio itself sends was never received at all.
        if !packet.via_mqtt && !ours {
            node.snr = Some(packet.rx_snr);
            node.rssi = packet.rx_rssi;
            if packet.hop_start > 0 {
                node.hops_away = Some(packet.hop_start.saturating_sub(packet.hop_limit));
            }
        }

        if let Some(mesh_packet::PayloadVariant::Decoded(data)) = packet.payload_variant {
            match PortNum::try_from(data.portnum) {
                Ok(PortNum::NodeinfoApp) => {
                    if let Ok(user) = pb::User::decode(data.payload.as_slice()) {
                        node.user = Some(user_from(user));
                    }
                }
                Ok(PortNum::NodeStatusApp) => {
                    if let Ok(status) = pb::StatusMessage::decode(data.payload.as_slice()) {
                        node.status = status_of(&status.status);
                        node.status_at = node.last_heard;
                    }
                }
                Ok(PortNum::PositionApp) => {
                    if let Some(position) = pb::Position::decode(data.payload.as_slice())
                        .ok()
                        .and_then(position_from)
                    {
                        node.position = Some(position);
                    }
                }
                Ok(PortNum::TelemetryApp) => {
                    if let Ok(pb::Telemetry {
                        variant: Some(telemetry::Variant::DeviceMetrics(metrics)),
                        ..
                    }) = pb::Telemetry::decode(data.payload.as_slice())
                    {
                        node.battery_level = metrics.battery_level.or(node.battery_level);
                        node.voltage = metrics.voltage.or(node.voltage);
                        node.channel_utilization =
                            metrics.channel_utilization.or(node.channel_utilization);
                    }
                }
                _ => {}
            }
        }

        node.clone()
    }
}

/// A message, or the answer to one, if that is what the packet carries.
fn said(packet: &pb::MeshPacket, now: u32) -> Option<Event> {
    let Some(mesh_packet::PayloadVariant::Decoded(data)) = &packet.payload_variant else {
        return None;
    };
    match PortNum::try_from(data.portnum) {
        Ok(PortNum::TextMessageApp) => {
            let reception = !packet.via_mqtt;
            Some(Event::Message(TextMessage {
                packet_id: packet.id,
                from: packet.from,
                to: packet.to,
                channel: packet.channel,
                text: String::from_utf8_lossy(&data.payload).into_owned(),
                at: packet.rx_time.filter(|t| *t > 0).unwrap_or(now),
                reply_id: (data.reply_id != 0).then_some(data.reply_id),
                sender_name: None,
                emoji: data.emoji != 0,
                snr: reception.then_some(packet.rx_snr).filter(|s| *s != 0.0),
                rssi: packet.rx_rssi.filter(|_| reception),
                hops_away: (reception && packet.hop_start > 0)
                    .then(|| packet.hop_start.saturating_sub(packet.hop_limit)),
                via_mqtt: packet.via_mqtt,
                sent_at: None,
                author: None,
                position: None,
                request_id: None,
            }))
        }
        // A position sent to the radio itself, rather than to everyone as
        // nodes do now and then, is said to it: a message of its own. One
        // that says nowhere is someone asking for the radio's.
        Ok(PortNum::PositionApp) if packet.to != BROADCAST => {
            let position = position_from(pb::Position::decode(data.payload.as_slice()).ok()?)?;
            let reception = !packet.via_mqtt;
            Some(Event::Message(TextMessage {
                packet_id: packet.id,
                from: packet.from,
                to: packet.to,
                channel: packet.channel,
                text: String::new(),
                at: packet.rx_time.filter(|t| *t > 0).unwrap_or(now),
                reply_id: None,
                sender_name: None,
                emoji: false,
                snr: reception.then_some(packet.rx_snr).filter(|s| *s != 0.0),
                rssi: packet.rx_rssi.filter(|_| reception),
                hops_away: (reception && packet.hop_start > 0)
                    .then(|| packet.hop_start.saturating_sub(packet.hop_limit)),
                via_mqtt: packet.via_mqtt,
                sent_at: None,
                author: None,
                position: Some(position),
                request_id: (data.request_id != 0).then_some(data.request_id),
            }))
        }
        Ok(PortNum::WaypointApp) => {
            let waypoint = pb::Waypoint::decode(data.payload.as_slice()).ok()?;
            Some(Event::Waypoint(crate::waypoint::HeardWaypoint {
                packet_id: packet.id,
                from: packet.from,
                to: packet.to,
                channel: packet.channel,
                at: packet.rx_time.filter(|t| *t > 0).unwrap_or(now),
                via_mqtt: packet.via_mqtt,
                waypoint: waypoint.into(),
            }))
        }
        Ok(PortNum::AdminApp) if data.request_id != 0 => {
            let admin = pb::AdminMessage::decode(data.payload.as_slice()).ok()?;
            Some(Event::AdminAnswer {
                request_id: data.request_id,
                from: packet.from,
                admin: Box::new(admin),
            })
        }
        // Only answers: a request to us the firmware answers on its own.
        Ok(PortNum::TracerouteApp) if data.request_id != 0 => {
            let discovery = pb::RouteDiscovery::decode(data.payload.as_slice()).ok()?;
            Some(Event::Traceroute(TracerouteAnswer {
                request_id: data.request_id,
                from: packet.from,
                route: discovery.route,
                snr_towards: snrs(&discovery.snr_towards),
                route_back: discovery.route_back,
                snr_back: snrs(&discovery.snr_back),
            }))
        }
        Ok(PortNum::RoutingApp) if data.request_id != 0 => {
            let routing = pb::Routing::decode(data.payload.as_slice()).ok()?;
            let error = match routing.variant {
                Some(pb::routing::Variant::ErrorReason(reason)) => reason,
                // A route request or reply is not an answer to anything sent.
                _ => return None,
            };
            Some(Event::Ack(Ack {
                packet_id: data.request_id,
                from: packet.from,
                error: (error != pb::routing::Error::None as i32).then(|| {
                    enum_name(error, |v| {
                        pb::routing::Error::try_from(v)
                            .ok()
                            .map(|e| e.as_str_name())
                    })
                }),
                way: AckWay::of(packet.transport_mechanism),
            }))
        }
        _ => None,
    }
}

pub(crate) fn user_from(user: pb::User) -> User {
    User {
        long_name: user.long_name,
        short_name: user.short_name,
        hw_model: hw_model_name(user.hw_model),
        role: role_name(user.role),
        public_key: user.public_key,
        licensed: user.is_licensed,
        unmessagable: user.is_unmessagable.unwrap_or(false),
    }
}

/// A position, if it says where. Zero for both is what an unset one reads as.
pub fn position_from(position: pb::Position) -> Option<Position> {
    let (latitude, longitude) = (position.latitude_i?, position.longitude_i?);
    if latitude == 0 && longitude == 0 {
        return None;
    }
    Some(Position {
        latitude: f64::from(latitude) * 1e-7,
        longitude: f64::from(longitude) * 1e-7,
        altitude: position.altitude,
        radius: radius(position.precision_bits),
        source: match pb::position::LocSource::try_from(position.location_source) {
            Ok(pb::position::LocSource::LocManual) => Some(PositionSource::Manual),
            Ok(pb::position::LocSource::LocInternal) => Some(PositionSource::Internal),
            Ok(pb::position::LocSource::LocExternal) => Some(PositionSource::External),
            _ => None,
        },
    })
}

/// A coordinate, in 1e-7 degrees, as a channel with so many bits of
/// precision shares it: the middle of the cell it falls in, as the firmware
/// rounds it; as it is with 32 bits or more.
pub fn truncated(coordinate: i32, precision_bits: u32) -> i32 {
    if precision_bits == 0 || precision_bits >= 32 {
        return coordinate;
    }
    let bits = coordinate.cast_unsigned() & (u32::MAX << (32 - precision_bits));
    bits.wrapping_add(1 << (31 - precision_bits)).cast_signed()
}

/// How far, in metres, a position shared rounded may be from where the node
/// is: half the side of the cell its precision rounds to, as the official
/// apps tell it. None when it is exact (32 bits) or does not say (0).
pub fn radius(precision_bits: u32) -> Option<u32> {
    if !(1..32).contains(&precision_bits) {
        return None;
    }
    // A degree of latitude is about 111 320 m; coordinates go by 1e-7 degrees.
    let side = f64::from(1_u32 << (32 - precision_bits)) * 1e-7 * 111_320.0;
    // Under 1 m and over 3000 km cannot happen with 1 to 31 bits.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Some((side / 2.0).round() as u32)
}

/// The protobuf name of an enum value, or the number when these protobufs are
/// older than the firmware that sent it.
fn enum_name(value: i32, name: impl Fn(i32) -> Option<&'static str>) -> String {
    name(value).map_or_else(|| value.to_string(), str::to_owned)
}

fn hw_model_name(value: i32) -> String {
    enum_name(value, |v| {
        HardwareModel::try_from(v).ok().map(|m| m.as_str_name())
    })
}

fn role_name(value: i32) -> String {
    enum_name(value, |v| {
        config::device_config::Role::try_from(v)
            .ok()
            .map(|r| r.as_str_name())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use from_radio::PayloadVariant as V;

    fn offset(state: &MeshState) -> Option<i64> {
        state.clock.and_then(|clock| clock.offset)
    }

    fn in_sync() -> MeshState {
        MeshState {
            link: LinkState::Ready,
            ..MeshState::default()
        }
    }

    #[test]
    fn packets_show_the_clock_as_it_is_each_time() {
        let mut state = in_sync();
        assert_eq!(state.clock_shown(Some(17_000), 20_000).len(), 1);
        assert_eq!(offset(&state), Some(-3_000));
        // A few seconds off: kept, but not told.
        assert!(state.clock_shown(Some(17_302), 20_300).is_empty());
        assert_eq!(offset(&state), Some(-2_998));
        // Back too, as on a radio that lost it.
        assert_eq!(state.clock_shown(Some(13_000), 20_400).len(), 1);
        assert_eq!(offset(&state), Some(-7_400));
    }

    #[test]
    fn a_clock_with_no_time_shows_none_until_one_with_time() {
        let mut state = in_sync();
        state.clock_shown(None, 10_000);
        assert_eq!(state.clock.map(|c| c.offset), Some(None));
        state.clock_shown(Some(0), 10_010);
        assert_eq!(state.clock.map(|c| c.offset), Some(None));
        state.clock_shown(Some(10_020), 10_020);
        assert_eq!(offset(&state), Some(0));
        // Set, what was shown before is gone.
        state.clock_shown(Some(13_630), 10_030);
        state.clock_set(10_040);
        assert_eq!(offset(&state), Some(0));
    }

    #[test]
    fn a_packet_shows_the_clock_only_a_while_after_it_is_in_sync() {
        let mut state = MeshState {
            link: LinkState::Syncing,
            ..MeshState::default()
        };
        let packet = |rx_time| pb::FromRadio {
            payload_variant: Some(V::Packet(pb::MeshPacket {
                from: 0x1234,
                rx_time,
                ..pb::MeshPacket::default()
            })),
            ..pb::FromRadio::default()
        };
        state.apply(packet(Some(5_000)), 10_000);
        assert_eq!(state.clock, None);
        // What it kept for its client meanwhile comes dated long ago.
        state.link = LinkState::Ready;
        state.clock_from = 10_030;
        state.apply(packet(Some(5_000)), 10_010);
        assert_eq!(state.clock, None);
        let events = state.apply(packet(None), 10_030);
        assert!(events.contains(&Event::Clock(Some(RadioClock {
            offset: None,
            at: 10_030
        }))));
    }

    #[test]
    fn a_part_of_a_nodes_settings_is_asked_for_as_the_firmware_numbers_it() {
        use pb::admin_message::{ConfigType, ModuleConfigType, PayloadVariant as A};
        assert_eq!(
            settings_request("config.device"),
            Some(A::GetConfigRequest(ConfigType::DeviceConfig as i32))
        );
        assert_eq!(
            settings_request("config.security"),
            Some(A::GetConfigRequest(ConfigType::SecurityConfig as i32))
        );
        assert_eq!(
            settings_request("module.external_notification"),
            Some(A::GetModuleConfigRequest(
                ModuleConfigType::ExtnotifConfig as i32
            ))
        );
        assert_eq!(
            settings_request("module.paxcounter"),
            Some(A::GetModuleConfigRequest(
                ModuleConfigType::PaxcounterConfig as i32
            ))
        );
        assert_eq!(settings_request("channel.0"), Some(A::GetChannelRequest(1)));
        assert_eq!(settings_request("channel.8"), None);
        assert_eq!(settings_request("owner"), Some(A::GetOwnerRequest(true)));
        assert_eq!(settings_request("config.nothing"), None);

        let mut settings = Settings::default();
        assert!(settings.keep_answer(&pb::AdminMessage {
            payload_variant: Some(A::GetModuleConfigResponse(pb::ModuleConfig {
                payload_variant: Some(pb::module_config::PayloadVariant::Mqtt(Default::default())),
            })),
            ..Default::default()
        }));
        assert!(settings.modules.contains_key("mqtt"));
    }

    fn from_radio(variant: V) -> pb::FromRadio {
        pb::FromRadio {
            id: 0,
            payload_variant: Some(variant),
        }
    }

    fn packet(from: u32, port: PortNum, payload: Vec<u8>) -> pb::MeshPacket {
        pb::MeshPacket {
            from,
            to: 0xffff_ffff,
            rx_snr: 6.5,
            rx_rssi: Some(-90),
            hop_start: 5,
            hop_limit: 3,
            payload_variant: Some(mesh_packet::PayloadVariant::Decoded(pb::Data {
                portnum: port as i32,
                payload,
                ..Default::default()
            })),
            ..Default::default()
        }
    }

    fn ready() -> MeshState {
        MeshState {
            link: LinkState::Ready,
            ..Default::default()
        }
    }

    /// What changed, but what it showed of its clock.
    fn but_clock(events: Vec<Event>) -> Vec<Event> {
        events
            .into_iter()
            .filter(|event| !matches!(event, Event::Clock(_)))
            .collect()
    }

    #[test]
    fn a_packet_from_a_stranger_makes_a_node() {
        let mut state = ready();
        let events = but_clock(state.apply(
            from_radio(V::Packet(packet(
                0x1234_5678,
                PortNum::TextMessageApp,
                vec![],
            ))),
            1000,
        ));

        let node = &state.nodes[&0x1234_5678];
        assert_eq!(node.id(), "!12345678");
        assert_eq!(node.last_heard, Some(1000));
        assert_eq!(node.snr, Some(6.5));
        assert_eq!(node.rssi, Some(-90));
        assert_eq!(node.hops_away, Some(2));
        assert!(matches!(events.first(), Some(Event::Packet(h)) if h.from == 0x1234_5678));
        assert_eq!(events.get(1), Some(&Event::Node(node.clone())));
    }

    #[test]
    fn a_rounded_position_says_how_far_off_it_may_be() {
        // As the official apps tell them.
        assert_eq!(radius(13), Some(2918));
        assert_eq!(radius(16), Some(365));
        assert_eq!(radius(32), None);
        assert_eq!(radius(0), None);
    }

    #[test]
    fn a_shared_position_is_rounded_as_the_firmware_does() {
        // As worked out apart, by the firmware's own arithmetic.
        assert_eq!(truncated(433_623_000, 13), 433_848_320);
        assert_eq!(truncated(-84_115_000, 13), -84_148_224);
        assert_eq!(truncated(433_623_000, 16), 433_618_944);
        assert_eq!(truncated(-84_115_000, 32), -84_115_000);
        assert_eq!(truncated(-84_115_000, 0), -84_115_000);
    }

    #[test]
    fn a_waypoint_heard_is_told_whole() {
        let shared = pb::Waypoint {
            id: 77,
            latitude_i: Some(433_623_000),
            longitude_i: Some(-84_115_000),
            name: "Cumbre".into(),
            icon: 0x26F0,
            geofence_radius: 100,
            ..Default::default()
        };
        let mut heard = packet(7, PortNum::WaypointApp, shared.encode_to_vec());
        heard.channel = 2;
        let Some(Event::Waypoint(heard)) = said(&heard, 1000) else {
            panic!("no waypoint told");
        };
        assert_eq!((heard.from, heard.channel, heard.at), (7, 2, 1000));
        assert_eq!(heard.waypoint.id, 77);
        assert_eq!(heard.waypoint.name, "Cumbre");
        assert_eq!(heard.waypoint.emoji(), '⛰');
        assert!(heard.waypoint.is_fenced());
    }

    #[test]
    fn a_position_sent_to_the_radio_is_said_to_it() {
        let here = pb::Position {
            latitude_i: Some(433_623_000),
            longitude_i: Some(-84_115_000),
            ..Default::default()
        };
        let mut to_us = packet(7, PortNum::PositionApp, here.encode_to_vec());
        to_us.to = 9;
        if let Some(mesh_packet::PayloadVariant::Decoded(data)) = &mut to_us.payload_variant {
            data.request_id = 42;
        }
        let Some(Event::Message(heard)) = said(&to_us, 1000) else {
            panic!("a message");
        };
        assert_eq!(heard.text, "");
        assert_eq!(heard.request_id, Some(42));
        let at = heard.position.expect("where");
        assert!((at.latitude - 43.3623).abs() < 1e-9);

        // To everyone, as nodes say where they are now and then: no message.
        let to_all = packet(7, PortNum::PositionApp, here.encode_to_vec());
        assert_eq!(said(&to_all, 1000), None);
        // Empty, asking for ours: none either.
        let mut asking = packet(7, PortNum::PositionApp, Vec::new());
        asking.to = 9;
        assert_eq!(said(&asking, 1000), None);
    }

    #[test]
    fn nodeinfo_says_who_it_is() {
        let mut state = ready();
        let user = pb::User {
            long_name: "Faro".into(),
            short_name: "FARO".into(),
            hw_model: HardwareModel::HeltecV3 as i32,
            role: config::device_config::Role::Router as i32,
            ..Default::default()
        };
        state.apply(
            from_radio(V::Packet(packet(
                7,
                PortNum::NodeinfoApp,
                user.encode_to_vec(),
            ))),
            1,
        );
        let user = state.nodes[&7].user.clone().unwrap();
        assert_eq!(user.long_name, "Faro");
        assert_eq!(user.hw_model, "HELTEC_V3");
        assert_eq!(user.role, "ROUTER");
    }

    #[test]
    fn position_and_battery_are_kept() {
        let mut state = ready();
        let position = pb::Position {
            latitude_i: Some(433_623_000),
            longitude_i: Some(-84_115_000),
            ..Default::default()
        };
        state.apply(
            from_radio(V::Packet(packet(
                7,
                PortNum::PositionApp,
                position.encode_to_vec(),
            ))),
            1,
        );
        let telemetry = pb::Telemetry {
            variant: Some(telemetry::Variant::DeviceMetrics(pb::DeviceMetrics {
                battery_level: Some(87),
                ..Default::default()
            })),
            ..Default::default()
        };
        state.apply(
            from_radio(V::Packet(packet(
                7,
                PortNum::TelemetryApp,
                telemetry.encode_to_vec(),
            ))),
            2,
        );

        let node = &state.nodes[&7];
        let position = node.position.unwrap();
        assert!((position.latitude - 43.3623).abs() < 1e-9);
        assert!((position.longitude + 8.4115).abs() < 1e-9);
        assert_eq!(node.battery_level, Some(87));
    }

    #[test]
    fn mqtt_does_not_count_as_reception() {
        let mut state = ready();
        let mut via = packet(7, PortNum::TextMessageApp, vec![]);
        via.via_mqtt = true;
        state.apply(from_radio(V::Packet(via)), 1);
        let node = &state.nodes[&7];
        assert!(node.via_mqtt);
        assert_eq!(node.snr, None);
        assert_eq!(node.hops_away, None);
    }

    #[test]
    fn the_radio_does_not_hear_itself() {
        let mut state = ready();
        state.local = Some(LocalNode {
            num: 7,
            ..Default::default()
        });
        state.apply(
            from_radio(V::Packet(packet(7, PortNum::TelemetryApp, vec![]))),
            5,
        );
        let node = &state.nodes[&7];
        assert_eq!(node.last_heard, Some(5));
        assert_eq!(node.snr, None);
        assert_eq!(node.rssi, None);
    }

    #[test]
    fn syncing_is_quiet() {
        let mut state = MeshState {
            link: LinkState::Syncing,
            ..Default::default()
        };
        let events = state.apply(
            from_radio(V::NodeInfo(pb::NodeInfo {
                num: 7,
                last_heard: 10,
                ..Default::default()
            })),
            1,
        );
        assert!(events.is_empty());
        assert_eq!(state.nodes[&7].last_heard, Some(10));
    }

    #[test]
    fn which_nodes_the_radio_has_is_known_once_it_is_read() {
        // Kept from before: 5, which the radio no longer has, and 7.
        let mut state = MeshState {
            link: LinkState::Disconnected,
            nodes: [5, 7].map(|num| (num, Node::new(num))).into(),
            ..Default::default()
        };
        state.link_to(LinkState::Syncing);
        state.apply(
            from_radio(V::NodeInfo(pb::NodeInfo {
                num: 7,
                ..Default::default()
            })),
            1,
        );
        state.apply(
            from_radio(V::NodeInfo(pb::NodeInfo {
                num: 9,
                ..Default::default()
            })),
            1,
        );
        // Not known while it is read.
        assert!(state.nodes.values().all(|n| n.on_radio.is_none()));
        state.link_to(LinkState::Ready);
        let on_radio = |state: &MeshState, num| state.nodes[&num].on_radio;
        assert_eq!(
            [5, 7, 9].map(|num| on_radio(&state, num)),
            [Some(false), Some(true), Some(true)]
        );
        // Heard again, the radio keeps it once more.
        state.apply(
            from_radio(V::Packet(packet(5, PortNum::TextMessageApp, vec![]))),
            2,
        );
        assert_eq!(on_radio(&state, 5), Some(true));
        // A drop and a read cut short leave it as it was known.
        state.link_to(LinkState::Disconnected);
        state.link_to(LinkState::Syncing);
        state.link_to(LinkState::Disconnected);
        assert_eq!(on_radio(&state, 9), Some(true));
    }

    #[test]
    fn a_node_says_its_status_and_the_radio_its_own() {
        let mut state = ready();
        state.local = Some(LocalNode {
            num: 1,
            ..Default::default()
        });
        let says = |text: &str| {
            pb::StatusMessage {
                status: text.into(),
            }
            .encode_to_vec()
        };
        state.apply(
            from_radio(V::Packet(packet(
                7,
                PortNum::NodeStatusApp,
                says(" En ruta "),
            ))),
            50,
        );
        assert_eq!(state.nodes[&7].status.as_deref(), Some("En ruta"));
        assert_eq!(state.nodes[&7].status_at, Some(50));
        // Nothing said is no status.
        state.apply(
            from_radio(V::Packet(packet(7, PortNum::NodeStatusApp, says("")))),
            60,
        );
        assert_eq!(state.nodes[&7].status, None);
        // The radio's own, from its settings.
        state.nodes.insert(1, Node::new(1));
        state.apply(
            from_radio(V::ModuleConfig(pb::ModuleConfig {
                payload_variant: Some(pb::module_config::PayloadVariant::Statusmessage(
                    pb::module_config::StatusMessageConfig {
                        node_status: "En casa".into(),
                    },
                )),
            })),
            70,
        );
        assert_eq!(state.nodes[&1].status.as_deref(), Some("En casa"));
        assert_eq!(state.nodes[&1].status_at, None);
    }

    #[test]
    fn another_node_behind_the_radio_keeps_the_mesh_heard() {
        let mut state = ready();
        state.apply(
            from_radio(V::MyInfo(pb::MyNodeInfo {
                my_node_num: 1,
                ..Default::default()
            })),
            1,
        );
        state.apply(
            from_radio(V::Metadata(pb::DeviceMetadata {
                firmware_version: "2.7.0".into(),
                ..Default::default()
            })),
            1,
        );
        state.apply(
            from_radio(V::Packet(packet(7, PortNum::TextMessageApp, vec![]))),
            1,
        );
        state.apply(
            from_radio(V::MyInfo(pb::MyNodeInfo {
                my_node_num: 2,
                ..Default::default()
            })),
            1,
        );
        assert!(state.nodes.contains_key(&7));
        let local = state.local.unwrap();
        assert_eq!(local.num, 2);
        // What the old node said of itself is not the new one's.
        assert_eq!(local.firmware_version, None);
    }

    #[test]
    fn a_text_message_is_heard() {
        let mut state = ready();
        let mut sent = packet(7, PortNum::TextMessageApp, "hola".into());
        sent.id = 42;
        sent.channel = 4;
        if let Some(mesh_packet::PayloadVariant::Decoded(data)) = &mut sent.payload_variant {
            data.reply_id = 41;
        }
        let events = but_clock(state.apply(from_radio(V::Packet(sent)), 100));
        let Some(Event::Message(message)) = events.last() else {
            panic!("a message, after the node");
        };
        assert_eq!(message.packet_id, 42);
        assert_eq!(message.text, "hola");
        assert_eq!(message.to, BROADCAST);
        assert_eq!(message.channel, 4);
        assert_eq!(message.reply_id, Some(41));
        assert_eq!(message.hops_away, Some(2));
        assert!(matches!(
            events.as_slice(),
            [Event::Packet(_), Event::Node(_), Event::Message(_)]
        ));
    }

    #[test]
    fn a_message_counts_while_syncing() {
        let mut state = MeshState {
            link: LinkState::Syncing,
            ..Default::default()
        };
        let events = state.apply(
            from_radio(V::Packet(packet(7, PortNum::TextMessageApp, "hola".into()))),
            1,
        );
        assert!(matches!(
            events.as_slice(),
            [Event::Packet(_), Event::Message(_)]
        ));
    }

    fn routing(from: u32, request_id: u32, error: pb::routing::Error) -> pb::MeshPacket {
        let body = pb::Routing {
            variant: Some(pb::routing::Variant::ErrorReason(error as i32)),
            ..Default::default()
        };
        let mut answer = packet(from, PortNum::RoutingApp, body.encode_to_vec());
        if let Some(mesh_packet::PayloadVariant::Decoded(data)) = &mut answer.payload_variant {
            data.request_id = request_id;
        }
        answer
    }

    #[test]
    fn answers_to_what_was_sent_are_heard() {
        let mut state = ready();
        let events = state.apply(
            from_radio(V::Packet(routing(9, 42, pb::routing::Error::None))),
            1,
        );
        assert_eq!(
            events.last(),
            Some(&Event::Ack(Ack {
                packet_id: 42,
                from: 9,
                error: None,
                way: AckWay::Air,
            }))
        );
        let events = state.apply(
            from_radio(V::Packet(routing(1, 43, pb::routing::Error::MaxRetransmit))),
            1,
        );
        let Some(Event::Ack(ack)) = events.last() else {
            panic!("an ack");
        };
        assert_eq!(ack.error.as_deref(), Some("MAX_RETRANSMIT"));
    }

    #[test]
    fn how_an_answer_came_is_told() {
        let mut state = ready();
        for (transport, way) in [
            (mesh_packet::TransportMechanism::TransportMqtt, AckWay::Mqtt),
            (
                mesh_packet::TransportMechanism::TransportMulticastUdp,
                AckWay::Network,
            ),
            (mesh_packet::TransportMechanism::TransportLora, AckWay::Air),
            (
                mesh_packet::TransportMechanism::TransportInternal,
                AckWay::Air,
            ),
        ] {
            let mut answer = routing(1, 42, pb::routing::Error::None);
            answer.transport_mechanism = transport as i32;
            let events = state.apply(from_radio(V::Packet(answer)), 1);
            let Some(Event::Ack(ack)) = events.last() else {
                panic!("an ack");
            };
            assert_eq!(ack.way, way, "{transport:?}");
        }
    }

    #[test]
    fn a_traceroute_answer_is_heard() {
        let mut state = ready();
        let discovery = pb::RouteDiscovery {
            route: vec![5, UNKNOWN_HOP],
            snr_towards: vec![24, -128, 10],
            route_back: vec![5],
            snr_back: vec![-6, 40],
        };
        let mut answer = packet(9, PortNum::TracerouteApp, discovery.encode_to_vec());
        if let Some(mesh_packet::PayloadVariant::Decoded(data)) = &mut answer.payload_variant {
            data.request_id = 42;
        }
        let events = state.apply(from_radio(V::Packet(answer)), 1);
        let Some(Event::Traceroute(traced)) = events.last() else {
            panic!("a traceroute answer");
        };
        assert_eq!(traced.request_id, 42);
        assert_eq!(traced.from, 9);
        assert_eq!(traced.route, [5, UNKNOWN_HOP]);
        assert_eq!(traced.snr_towards, [Some(6.0), None, Some(2.5)]);
        assert_eq!(traced.snr_back, [Some(-1.5), Some(10.0)]);
    }

    #[test]
    fn a_traceroute_request_is_not_an_answer() {
        let mut state = ready();
        let request = packet(
            9,
            PortNum::TracerouteApp,
            pb::RouteDiscovery::default().encode_to_vec(),
        );
        let events = state.apply(from_radio(V::Packet(request)), 1);
        assert!(!events.iter().any(|e| matches!(e, Event::Traceroute(_))));
    }

    #[test]
    fn each_module_is_kept_by_its_name() {
        let mut state = ready();
        let telemetry = pb::ModuleConfig {
            payload_variant: Some(pb::module_config::PayloadVariant::Telemetry(
                pb::module_config::TelemetryConfig {
                    device_update_interval: 900,
                    ..Default::default()
                },
            )),
        };
        state.apply(from_radio(V::ModuleConfig(telemetry.clone())), 1);
        assert_eq!(state.settings.modules.get("telemetry"), Some(&telemetry));
        assert_eq!(state.settings.modules.len(), 1);
    }

    #[test]
    fn channels_keep_no_key() {
        let mut state = ready();
        state.apply(
            from_radio(V::Channel(pb::Channel {
                index: 1,
                settings: Some(pb::ChannelSettings {
                    name: "Galicia".into(),
                    psk: vec![1],
                    ..Default::default()
                }),
                role: pb::channel::Role::Secondary as i32,
            })),
            1,
        );
        assert_eq!(
            state.channels[&1],
            Channel {
                index: 1,
                name: "Galicia".into(),
                role: "SECONDARY".into()
            }
        );
    }
}
