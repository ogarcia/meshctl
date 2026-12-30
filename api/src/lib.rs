// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! What travels between the daemon and its clients: the web interface today,
//! a CLI or a TUI tomorrow. Every client reads the same types the daemon
//! writes, so a change here is a compile error wherever it matters.
//!
//! Nothing here is text for people. Errors, states, roles and models travel as
//! codes, and each client puts them in its own words and language.

/// The longest text a MeshCore radio sends, in bytes: ten of its cipher's
/// blocks, as its firmware has it (`MAX_TEXT_LEN`). Shorter than Meshtastic's.
pub const MESHCORE_TEXT_BYTES: usize = 160;

/// The longest text a MeshCore radio sends where it goes: to a node, all of
/// [`MESHCORE_TEXT_BYTES`]; on a channel, what its name and a `": "` before
/// it leave, as the radio writes them in front, cutting what does not fit.
pub fn meshcore_text_bytes(channel_sender: Option<&str>) -> usize {
    match channel_sender {
        Some(name) => MESHCORE_TEXT_BYTES.saturating_sub(name.len() + 2),
        None => MESHCORE_TEXT_BYTES,
    }
}

pub mod auto_replies;
pub mod events;
pub mod link;
pub mod mark;
pub mod targets;
pub mod waypoints;

use serde::{Deserialize, Serialize};

/// Where version 1 of the API is served.
pub const API_V1: &str = "/api/v1";

/// The header that carries the access token, when the daemon is given one.
///
/// Not `Authorization`, so that it can sit behind a proxy that uses that one
/// for its own authentication (basic auth in nginx, say) without the two
/// stepping on each other.
pub const TOKEN_HEADER: &str = "x-meshctl-token";

/// What is answering.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Version {
    /// The program's name.
    #[cfg_attr(feature = "openapi", schema(example = "meshctl"))]
    pub name: String,
    /// Its version, as Cargo writes it.
    #[cfg_attr(feature = "openapi", schema(example = "0.1.0"))]
    pub version: String,
    /// The commit it was built from, short; none if that was not known.
    #[cfg_attr(feature = "openapi", schema(example = "a46d60f"))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
}

/// Why a request was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// The access token is missing or wrong.
    Unauthorized,
    /// There is nothing at that address.
    NotFound,
    /// The request does not say what it should.
    BadRequest,
    /// A radio needs a name.
    InvalidName,
    /// That is not where a radio can be: neither `host`, `host:port`, nor the
    /// path of a serial device.
    InvalidAddress,
    /// This meshctl cannot talk to that kind of radio yet.
    UnsupportedKind,
    /// The radio is not connected, so nothing can be sent through it now.
    RadioNotConnected,
    /// A message needs some text, no longer than the radio sends whole (200
    /// bytes on Meshtastic, 160 on MeshCore, and on a MeshCore channel less
    /// its name and a `": "`), and either a channel the radio has or a node,
    /// not both.
    InvalidMessage,
    /// Not a node that can be traced or asked: everyone, or the radio itself.
    InvalidNode,
    /// The radio traced a route too recently, or the same request is still
    /// waiting for its answer; try again in a moment.
    TooSoon,
    /// Not settings the radio can have; the reference says what each takes.
    InvalidSettings,
    /// The radio did not answer the request a change of settings starts with.
    RadioDidNotAnswer,
    /// The radio would not do it.
    RadioRefused,
    /// The UDP port meshctl was given to take radios' logs on by syslog,
    /// `MESHCTL_SYSLOG_PORT`, is taken by something else on its machine.
    SyslogPortBusy,
    /// The radio has no such channel, or it is disabled.
    InvalidChannel,
    /// Not a button a radio can have: a colour that is not `#rrggbb`, text of
    /// other than up to four bytes of text, or an emoji that is not one.
    InvalidBadge,
    /// Not an order of the radios: every radio's id, each once, and no other.
    InvalidOrder,
    /// Not an area on the map: south over north, west past east, wider than
    /// the world, or off it.
    InvalidMapView,
    /// A channel with the very name and key of another the radio has: on
    /// the air, and to the radio, it would be that same channel.
    DuplicateChannel,
    /// A position more precise than a public channel takes: the radio would
    /// cut it down.
    PublicChannelPrecision,
    /// Not a link meshctl reads: a Meshtastic contact or channels.
    InvalidLink,
    /// The radio has not the free slots the link's channels take.
    NoFreeSlots,
    /// A node the radio knows no path to, for a request that goes only
    /// direct, as MeshCore's anonymous ones: once its path is known, from
    /// its advert or a message, it can be asked.
    NoPath,
    /// A room, repeater or sensor did not take the password.
    WrongPassword,
    /// Not a node the radio knows that takes logins: a room, a repeater or a
    /// sensor.
    NoLogin,
    /// A node the radio no longer has in its own list: meshctl alone keeps
    /// it, as heard before.
    NotOnRadio,
    /// What only a node's admin may do: the radio is logged in to it as
    /// less, on MeshCore; on Meshtastic, the node does not take the radio's
    /// key as one of its admin keys.
    NotAdmin,
    /// Not an automatic reply: no name, no trigger, nothing to answer with,
    /// a text of more than 200 bytes, or a place on a radio, channel or
    /// node there is not.
    InvalidAutoReply,
    /// A place to notify of messages on a radio, channel or node there is
    /// not.
    InvalidNotifications,
    /// Not a destination of notifications: no name, no address to reach
    /// its service, or one not of the web.
    InvalidTarget,
    /// The radio does not know where it is, or the channel it would go on
    /// shares no position.
    PositionNotShared,
    /// Not a waypoint that can be shared: nowhere, no name or one of more
    /// than 29 bytes, a description of more than 99, more than one emoji, an
    /// expiry gone by, or a fence that fences nothing sensible.
    InvalidWaypoint,
    /// A waypoint locked to another node: only that node may change or
    /// delete it for everyone.
    WaypointLocked,
    /// A node marked so that it cannot be so as well: a favourite, to be
    /// ignored; one ignored, to be a favourite or silent. Or so that it
    /// cannot be removed: a favourite, or one ignored. The mark it has goes
    /// first.
    NodeMarked,
    /// Not a copy of a radio meshctl reads, or one of the other mesh's: a
    /// Meshtastic radio takes a `.cfg`, as its apps and this API make; a
    /// MeshCore radio, the JSON this API makes.
    InvalidBackup,
    /// Not a radio link that can be worked out: an end nowhere on earth,
    /// the same place at both ends, an antenna lower than 0.5 m or higher
    /// than 3000 m, a radio outside 20 MHz to 20 GHz, or a coverage farther
    /// around than 100 km or with no name.
    InvalidRadioLink,
    /// The heights of the ground could not be had: their tiles cannot be
    /// fetched, as with no connection to the internet.
    NoTerrain,
    /// Something of a map, from where it comes, could not be had: it cannot
    /// be reached, as with no connection to the internet, and it is not
    /// kept.
    MapUnreachable,
    /// A vector tile that cannot be reached, nor is it kept, where a zone
    /// of maps downloaded has the same place with less detail: the map can
    /// show that, its detail as far as the zone was downloaded.
    MapZoneShallow,
    /// A zone of maps too large to download even at the least detail, or
    /// not a part of the world: west of east, south of north, not across
    /// the antimeridian.
    MapZoneTooLarge,
    /// Another zone of maps is being downloaded: one at a time.
    MapZoneBusy,
    /// Something failed within the daemon.
    MapZoneFailed,
}

/// The body of every error the API answers with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Error {
    pub error: ErrorCode,
    /// With `invalid_settings`, which setting it is, where it can be told:
    /// as the API names it (`tx_power`, `bluetooth_name`…), whether meshctl
    /// or the radio would not have it. Left out otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(example = "tx_power"))]
    pub setting: Option<String>,
}

impl From<ErrorCode> for Error {
    fn from(error: ErrorCode) -> Self {
        Self {
            error,
            setting: None,
        }
    }
}

/// How a radio is identified in the API.
pub type RadioId = i64;

/// Which mesh a radio speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum RadioKind {
    Meshtastic,
    Meshcore,
}

/// A radio meshctl knows of, and how its link is doing.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Radio {
    pub id: RadioId,
    #[cfg_attr(feature = "openapi", schema(example = "Home"))]
    pub name: String,
    pub kind: RadioKind,
    /// `host`, `host:port`, or the path of a serial device with an optional
    /// `@speed`.
    #[cfg_attr(feature = "openapi", schema(example = "192.168.1.10:4403"))]
    pub address: String,
    /// Whether meshctl connects to it on its own, when it starts and whenever
    /// the link drops.
    pub enabled: bool,
    /// Whether it has a button on the interface's rail.
    pub shown: bool,
    /// How its button looks.
    pub badge: Badge,
    /// Its node's short name, for a Meshtastic radio that told it: what its
    /// button shows when nothing else was picked for it.
    #[cfg_attr(feature = "openapi", schema(example = "G3L0"))]
    pub short_name: Option<String>,
    /// Its own node's number, once it told it: whose news are its own.
    #[serde(default)]
    pub node: Option<u32>,
    /// Its own node's battery, in percent, once told; over 100 means it is
    /// powered. A MeshCore radio says only its voltage, now and then asked
    /// for: how full it is goes in a straight line from 3.0 V to 4.2 V, and
    /// at 4.2 V or more it is taken as powered, as on USB.
    #[serde(default)]
    pub battery_level: Option<u32>,
    pub link: LinkState,
    /// When it was last connected and in sync, in seconds since the epoch;
    /// none if it never was. What meshctl shows of a radio that is not
    /// connected is what it knew then.
    pub last_connected: Option<i64>,
    /// How long ago its nodes have to have been heard to be on its map, in
    /// seconds; none for every node, however long ago. Its own is always
    /// there.
    #[serde(default)]
    pub map_max_age: Option<u32>,
    /// Whether its map shows the waypoints it heard and shared.
    #[serde(default = "shown")]
    pub map_waypoints: bool,
    /// The nodes whose tracks its map draws, by number.
    #[serde(default)]
    pub map_tracks: Vec<u32>,
    /// How many messages others wrote in its conversations that were not
    /// read yet, all of them.
    #[serde(default)]
    pub unread: u32,
    /// What its battery shows, how it is told whether it runs on it, and
    /// what battery it is.
    #[serde(default)]
    pub battery: BatterySettings,
    /// Whether it is told where the device meshctl runs on is, as it moves,
    /// where the app it runs within can tell it: a phone's.
    #[serde(default)]
    pub share_location: bool,
    /// Whether its MQTT broker, when meshctl links it there over TLS, has
    /// its certificate checked: unless told not to, for a broker of one's
    /// own whose certificate is signed by itself.
    #[serde(default = "checked")]
    pub mqtt_verify: bool,
    /// What its links and coverages are worked out with, where it was
    /// changed from what its settings or the usual antenna say.
    #[serde(default)]
    pub link_params: link::LinkParams,
}

fn checked() -> bool {
    true
}

/// Whether a radio's MQTT broker has its certificate checked, to keep.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RadioMqttVerify {
    pub verify: bool,
}

/// Whether a radio is told where the device meshctl runs on is, to keep.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RadioShareLocation {
    pub share: bool,
}

/// Where the device meshctl runs on is, as the app it runs within tells it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DevicePosition {
    /// In degrees.
    #[cfg_attr(feature = "openapi", schema(example = 43.3623))]
    pub latitude: f64,
    #[cfg_attr(feature = "openapi", schema(example = -8.4115))]
    pub longitude: f64,
    /// Above the sea, in metres, if known.
    #[serde(default)]
    pub altitude: Option<i32>,
    /// How far off it may be, in metres, if known.
    #[serde(default)]
    pub accuracy: Option<f32>,
}

/// Whether a radio runs on its battery or on power: as it says, or as said
/// here, for a board that does not tell. A Meshtastic radio says it is on
/// power, with a battery level over 100, whether it charges its battery or
/// has none; a MeshCore radio says only its voltage, which on some boards
/// does not tell USB from a battery just charged.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Power {
    /// As the radio says.
    #[default]
    Auto,
    /// Always on its battery: its level shown, at most full.
    Battery,
    /// Always on power.
    Plugged,
}

/// What a radio's battery shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum BatteryShown {
    /// Its level while it runs on its battery, a plug while on power.
    #[default]
    BatteryAndPlug,
    /// Its level while it runs on its battery; nothing while on power.
    BatteryOnly,
    /// Nothing.
    Hidden,
}

/// What battery a MeshCore radio has, to tell how full it is from its
/// voltage, as the firmware's tables of a resting cell's voltage do.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Chemistry {
    /// Li-ion or LiPo: 4.2 V full.
    #[default]
    Lithium,
    /// LiFePO4: 3.65 V full, and flat most of the way.
    Lifepo4,
}

/// A radio's battery: what it shows, how it is told whether it runs on it,
/// and, for a MeshCore radio, what battery it is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct BatterySettings {
    #[serde(default)]
    pub shown: BatteryShown,
    #[serde(default)]
    pub power: Power,
    #[serde(default)]
    pub chemistry: Chemistry,
}

/// What it takes to add a radio, or to change one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RadioSettings {
    #[cfg_attr(feature = "openapi", schema(example = "Home"))]
    pub name: String,
    pub kind: RadioKind,
    #[cfg_attr(feature = "openapi", schema(example = "192.168.1.10:4403"))]
    pub address: String,
    #[serde(default = "enabled")]
    pub enabled: bool,
    /// Whether it has a button on the interface's rail. A radio hidden from
    /// it is still kept, and connected to if enabled.
    #[serde(default = "enabled")]
    pub shown: bool,
    /// How its button looks.
    #[serde(default)]
    pub badge: Badge,
}

fn enabled() -> bool {
    true
}

/// The colours of the interface's palette for radios' buttons, by name: each
/// one is shown in a tone of its own on each theme, light on the light one and
/// deep on the dark one, as the rail's own buttons are.
pub const BADGE_COLORS: [&str; 10] = [
    "amber", "coral", "pink", "grape", "violet", "blue", "cyan", "teal", "lime", "gray",
];

/// How a radio's button looks.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(default)]
pub struct Badge {
    /// Its colour: one of [`BADGE_COLORS`] by its name, or any other as
    /// `#rrggbb`; none for the rail's own.
    #[cfg_attr(feature = "openapi", schema(example = "amber"))]
    pub color: Option<String>,
    pub content: BadgeContent,
}

/// What a radio's button shows.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BadgeContent {
    /// The first letters of its name.
    #[default]
    Initials,
    /// Up to four bytes of text, as Meshtastic's short names: four letters,
    /// fewer with accents, or one emoji.
    Text { text: String },
    /// One emoji.
    Emoji { emoji: String },
    /// One of the interface's icons.
    Icon { icon: BadgeIcon },
}

/// The icons a radio's button can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum BadgeIcon {
    Meshtastic,
    Meshcore,
    Home,
    Building,
    Tower,
    Antenna,
    Router,
    Satellite,
    Car,
    Truck,
    Motorbike,
    Bike,
    Walk,
    Boat,
    Plane,
    Caravan,
    Mountain,
    Tent,
    Tree,
    Sun,
    SolarPanel,
    Lighthouse,
    Anchor,
    Compass,
    Backpack,
    Briefcase,
    Flask,
    Walkie,
    Flag,
    Star,
    Bolt,
    Heart,
}

impl BadgeIcon {
    /// Every one, in the order the interface offers them: eight a row, the
    /// radios and places, the ways of going, the outdoors, and things.
    pub const ALL: [Self; 32] = [
        Self::Meshtastic,
        Self::Meshcore,
        Self::Home,
        Self::Building,
        Self::Tower,
        Self::Antenna,
        Self::Router,
        Self::Satellite,
        Self::Car,
        Self::Truck,
        Self::Motorbike,
        Self::Bike,
        Self::Walk,
        Self::Boat,
        Self::Plane,
        Self::Caravan,
        Self::Mountain,
        Self::Tent,
        Self::Tree,
        Self::Sun,
        Self::SolarPanel,
        Self::Lighthouse,
        Self::Anchor,
        Self::Compass,
        Self::Backpack,
        Self::Briefcase,
        Self::Flask,
        Self::Walkie,
        Self::Flag,
        Self::Star,
        Self::Bolt,
        Self::Heart,
    ];
}

/// Where the interface's map was left for a radio: the area it showed, its
/// edges in degrees, to show it all again, on a screen of any size. Its
/// centre is within -180 and 180 of longitude; its edges may go past them,
/// as an area across the antimeridian does.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MapView {
    #[cfg_attr(feature = "openapi", schema(example = 43.2))]
    pub south: f64,
    #[cfg_attr(feature = "openapi", schema(example = -8.7))]
    pub west: f64,
    #[cfg_attr(feature = "openapi", schema(example = 43.5))]
    pub north: f64,
    #[cfg_attr(feature = "openapi", schema(example = -8.1))]
    pub east: f64,
}

/// What serde takes for a flag missing that is on unless said otherwise.
fn shown() -> bool {
    true
}

/// How long ago a radio's nodes have to have been heard to be on its map.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MapMaxAge {
    /// In seconds; none for every node.
    #[cfg_attr(feature = "openapi", schema(example = 86400))]
    pub max_age: Option<u32>,
}

/// Whether a radio's map draws a node's track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MapTrack {
    pub shown: bool,
}

/// Where a node was heard to be over a while, the oldest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NodeTrack {
    pub points: Vec<TrackPoint>,
}

/// A place a node was heard to be at: from when, and until when it went on
/// saying the same.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TrackPoint {
    /// In seconds since the epoch.
    #[cfg_attr(feature = "openapi", schema(example = 1_795_519_657))]
    pub at: i64,
    /// The last time it said it, in seconds since the epoch: `at` when once.
    #[cfg_attr(feature = "openapi", schema(example = 1_795_519_957))]
    pub until: i64,
    /// Degrees north.
    #[cfg_attr(feature = "openapi", schema(example = 43.3623))]
    pub latitude: f64,
    /// Degrees east.
    #[cfg_attr(feature = "openapi", schema(example = -8.4115))]
    pub longitude: f64,
    /// Metres above sea level.
    pub altitude: Option<i32>,
    /// How far, in metres, it may be from where the node was, as it shared
    /// it rounded; none when exact or not said.
    pub radius: Option<u32>,
}

impl MapView {
    /// Whether it is an area on the map: south under north, west before
    /// east, no wider than the world, its centre on it.
    pub fn is_valid(&self) -> bool {
        let centre = (self.west + self.east) / 2.0;
        (-90.0..=90.0).contains(&self.south)
            && (-90.0..=90.0).contains(&self.north)
            && self.south < self.north
            && self.west < self.east
            && self.east - self.west <= 360.0
            && (-180.0..=180.0).contains(&centre)
    }
}

/// How an automatic reply is told by its id.
pub type AutoReplyId = i64;

/// An automatic reply: what a message must say for meshctl to answer it on
/// its own, how it answers, and where.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AutoReply {
    pub id: AutoReplyId,
    #[serde(flatten)]
    pub settings: AutoReplySettings,
}

/// What an automatic reply is, as it is set.
///
/// The texts take variables, from the message answered: `{LONG_NAME}`,
/// `{SHORT_NAME}` and `{NODE_ID}` of who sent it, `{HOPS}` it took (also
/// `{NUMBER_HOPS}`), as many kangaroos, `{KANGAROO_HOPS}`, `{SNR}` and
/// `{RSSI}` it came with, its `{CHANNEL}`; and the `{DATE}` and `{TIME}`
/// it is answered at. One the message does not carry is left empty.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AutoReplySettings {
    /// What it is called, in the interface.
    #[cfg_attr(feature = "openapi", schema(example = "Ping"))]
    pub name: String,
    /// Off, it answers nowhere, its places kept.
    pub enabled: bool,
    /// What a message says to be answered, any of them: in any case, with or
    /// without accents, punctuation or emojis.
    #[cfg_attr(feature = "openapi", schema(example = json!(["ping", "test"])))]
    pub triggers: Vec<String>,
    pub matching: AutoReplyMatch,
    /// Whether it reacts to the message with the hops it took: 🎯 come
    /// direct, 1️⃣ to 🔟, or 🦘 for more.
    pub react: bool,
    /// The text it answers with; none, only the reaction.
    #[cfg_attr(feature = "openapi", schema(example = "🤖 Pong, {HOPS} 🦘"))]
    pub reply: Option<String>,
    /// Whether its texts go signed, 🤖 before them unless they start so
    /// already: as automatic replies are told apart, and not answered by
    /// others'. On unless said.
    #[serde(default = "signed_by_default")]
    pub sign: bool,
    /// The text it answers a message that came direct with, if another.
    #[cfg_attr(
        feature = "openapi",
        schema(example = "🤖 Pong, direct! 🎯 SNR: {SNR}dB RSSI: {RSSI}dBm")
    )]
    pub direct_reply: Option<String>,
    /// Where it answers.
    pub places: Vec<AutoReplyPlace>,
}

fn signed_by_default() -> bool {
    true
}

/// How a message is matched against an automatic reply's triggers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum AutoReplyMatch {
    /// The whole message is one of them: "Ping!" is "ping", "ping me" not.
    #[default]
    Whole,
    /// The message has one of them among its words.
    Word,
}

/// Where an automatic reply answers, on one radio.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AutoReplyPlace {
    /// Every direct conversation of the radio.
    Directs { radio: RadioId },
    /// The direct conversation with one node.
    Node { radio: RadioId, node: u32 },
    /// One channel, wherever it is on the radio. Given by its slot; told
    /// with its slot now, none if it is in none, and its name.
    Channel {
        radio: RadioId,
        channel: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
}

/// What holds every automatic reply back, whatever it is set to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AutoReplyLimits {
    /// No reply answers on a radio that hears its channel busier than this, in
    /// percent of the time, from 1 to 100; none, however busy. 25 unless set.
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(example = 25))]
    pub busy_channel: Option<u8>,
}

impl Default for AutoReplyLimits {
    fn default() -> Self {
        Self {
            busy_channel: Some(25),
        }
    }
}

impl AutoReplyLimits {
    /// Whether they are limits: a threshold from 1 to 100.
    pub fn is_valid(&self) -> bool {
        self.busy_channel
            .is_none_or(|busy| (1..=100).contains(&busy))
    }
}

/// What the app meshctl runs within lets be set, where it runs within one:
/// none of what it does not have.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AppSettings {
    /// Whether it goes on listening to the radios with the app closed, as
    /// a phone's app does only when it says so, with a notification of its
    /// own. On unless set otherwise.
    #[serde(default)]
    pub background: Option<bool>,
    /// Whether it can tell where the device is, as it moves, for radios to
    /// be told: a phone's. Not set, only said.
    #[serde(default)]
    pub locates: bool,
    /// Whether it saves a file the panel hands it at `POST /app/save`,
    /// asking where as the system does: a desktop's. Not set, only said.
    #[serde(default)]
    pub saves: bool,
}

/// What meshctl notifies of: messages heard where they are set to be, in
/// the app it runs within, or in a browser with the panel open that lets
/// it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Notifications {
    /// Whether it notifies at all: off unless set otherwise, but within an
    /// app, as on a phone or a desktop, where it is on.
    pub enabled: bool,
    /// Whether a notification says what the message says, or only who
    /// wrote it and where.
    pub show_text: bool,
    /// Where messages are notified of: every radio's direct conversations,
    /// unless set otherwise.
    pub places: Vec<NotificationPlace>,
}

/// Where messages are notified of, on one radio.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NotificationPlace {
    /// As an automatic reply's: every direct conversation, one node's, or
    /// a channel, wherever it is on the radio.
    pub place: AutoReplyPlace,
    /// On a channel, only the messages that mention the radio by its name,
    /// as `@Name` or `@[Name]`.
    #[serde(default)]
    pub mentions: bool,
}

/// A message notified of, as it is shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Notification {
    pub radio: RadioId,
    /// Its conversation: what opens on the notification.
    pub peer: Peer,
    pub message: MessageId,
    /// Who wrote it: their name, or their node's id.
    #[cfg_attr(feature = "openapi", schema(example = "Ana"))]
    pub sender: String,
    /// The radio's name, as given in meshctl.
    #[cfg_attr(feature = "openapi", schema(example = "Casa"))]
    pub radio_name: String,
    /// The channel's name, on a channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(example = "Galicia"))]
    pub channel: Option<String>,
    /// What it says; none unless notifications are to show it. Of a
    /// waypoint, its emoji and name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// What it is about when it is no message, `message` then 0: a waypoint
    /// shared by `sender`, or `sender` going in or out of its fence. Each
    /// client says it in its own words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waypoint: Option<WaypointNotice>,
    /// What it is about when it is no message nor waypoint, `message` then 0:
    /// a MeshCore radio heard a node it would add, and had no room for it.
    /// Its `peer` means nothing then: it opens on the radio's settings.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub contacts_full: bool,
    /// What it is about when it is about the radio's link, `message` then
    /// 0: lost a while, or back after it was told lost. Its `peer` means
    /// nothing then: it opens on the radio.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<LinkNotice>,
}

/// What happened to a radio's link, notified of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum LinkNotice {
    /// Lost, and not back for a while.
    Lost,
    /// Back, after it was told lost.
    Back,
}

/// A waypoint notified of, and what happened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct WaypointNotice {
    /// The waypoint's id: what opens on the notification, on the map.
    pub id: u32,
    pub event: WaypointEvent,
}

/// What happened to a waypoint notified of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum WaypointEvent {
    /// Shared, new, by the sender.
    Shared,
    /// The sender went into its fence.
    Entered,
    /// The sender went out of its fence.
    Left,
}

/// How busy a radio hears its channel, as it last said, if lately.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ChannelBusy {
    pub radio: RadioId,
    /// In percent of the time: Meshtastic's channel utilization, or, on
    /// MeshCore, the airtime its radio counts over the last minute. None if
    /// it has said nothing in a quarter of an hour.
    #[cfg_attr(feature = "openapi", schema(example = 12.5))]
    pub percent: Option<f32>,
}

/// The order of the automatic replies: every one's id, each once. A message
/// two of them would answer is answered by the first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AutoReplyOrder {
    pub auto_replies: Vec<AutoReplyId>,
}

/// A radio plugged in where meshctl runs, to pick rather than know its
/// address: a serial port that is a USB one, or, within an app that opens
/// them, as on Android, a device by USB.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PluggedRadio {
    /// What to give as the radio's address.
    #[cfg_attr(feature = "openapi", schema(example = "/dev/ttyACM0"))]
    pub address: String,
    /// Its vendor's and product's ids, `vvvv:pppp`, if it says.
    #[cfg_attr(feature = "openapi", schema(example = "239a:8029"))]
    pub ids: Option<String>,
    #[cfg_attr(feature = "openapi", schema(example = "RAKwireless"))]
    pub maker: Option<String>,
    #[cfg_attr(feature = "openapi", schema(example = "WisCore RAK4631 Board"))]
    pub product: Option<String>,
    /// Its USB chip, by its vendor, if known.
    #[cfg_attr(feature = "openapi", schema(example = "nRF52 (Adafruit)"))]
    pub chip: Option<String>,
    /// Whether it can be opened now: by USB on Android, not until the user
    /// lets meshctl use it.
    pub ready: bool,
}

/// The ways meshctl reaches radios here, beyond the network and serial
/// ports: those an app it runs within gives, as Android's.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ConnectionWays {
    /// Devices by USB, opened by the app, rather than by their paths.
    pub usb: bool,
    pub bluetooth: bool,
}

/// A radio heard nearby, by Bluetooth.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NearbyRadio {
    /// What to give as the radio's address.
    #[cfg_attr(feature = "openapi", schema(example = "ble://AA:BB:CC:DD:EE:FF"))]
    pub address: String,
    #[cfg_attr(feature = "openapi", schema(example = "Meshtastic_a1b2"))]
    pub name: Option<String>,
    /// How well it is heard, in dBm.
    #[cfg_attr(feature = "openapi", schema(example = -60))]
    pub rssi: Option<i16>,
    /// Its firmware, by the service it says it has.
    pub kind: Option<RadioKind>,
}

/// The radios heard nearby by Bluetooth, or none yet: until the user lets
/// meshctl use Bluetooth, which the app is asking.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NearbyRadios {
    pub allowed: bool,
    pub radios: Vec<NearbyRadio>,
}

/// A radio plugged in to ask leave for, by its address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PluggedAsk {
    #[cfg_attr(feature = "openapi", schema(example = "usb://239a:8029"))]
    pub address: String,
}

/// The order of the radios, as the interface lists them: every radio's id,
/// each once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RadioOrder {
    pub radios: Vec<RadioId>,
}

/// How the link to a radio is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum LinkState {
    /// Turned off: meshctl does not try to connect.
    Disabled,
    /// Not connected, and waiting to try again.
    Disconnected,
    /// Trying to connect.
    Connecting,
    /// Connected, and receiving the radio's configuration and node list.
    Syncing,
    /// Connected and up to date.
    Ready,
}

/// The daemon's link to the radio, and the radio itself once it has said who
/// it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Status {
    pub link: LinkState,
    /// Since when the link is as it is, in seconds since the epoch, while
    /// meshctl runs; none until it first changes.
    #[serde(default)]
    pub since: Option<i64>,
    pub local: Option<LocalNode>,
    /// The link meshctl keeps to a Meshtastic radio's MQTT broker for it,
    /// when the radio is set to reach MQTT through its client; none while
    /// it keeps none.
    #[serde(default)]
    pub mqtt_proxy: Option<MqttProxy>,
    /// The radio's own clock, as it last said it (MeshCore) or showed it on
    /// what it heard (Meshtastic); none until then, and while it is not
    /// connected.
    #[serde(default)]
    pub clock: Option<RadioClock>,
}

/// A radio's own clock, against the host meshctl runs on. meshctl sets it
/// when it is off by more than a minute, or knows no time: on connecting
/// and every hour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RadioClock {
    /// How many seconds it is ahead of the host's, behind if negative; none
    /// when it knows no time at all, as a Meshtastic radio with no clock of
    /// its own until a client or the mesh tells it.
    #[cfg_attr(feature = "openapi", schema(example = -7200))]
    pub offset: Option<i64>,
    /// When it was known so, in seconds since the epoch.
    #[cfg_attr(feature = "openapi", schema(example = 1_797_700_000))]
    pub at: i64,
}

/// The link meshctl keeps to a radio's MQTT broker, for it: what the radio
/// publishes goes through meshctl, and what comes from the broker back to
/// it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MqttProxy {
    /// The broker, as `host:port`.
    pub broker: String,
    pub state: MqttProxyState,
    /// Why it failed, when it did.
    #[serde(default)]
    pub error: Option<String>,
    /// Whether it failed as the broker's certificate was not trusted, which
    /// the radio's `mqtt_verify` can leave unchecked.
    #[serde(default)]
    pub untrusted: bool,
}

/// How the link to the broker is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum MqttProxyState {
    Connecting,
    Connected,
    /// Failed; tried again a while later.
    Failed,
}

/// How far a conversation was read: up to a message, the newest seen. A
/// conversation is read on, never back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ConversationRead {
    /// The channel's slot, for a channel's conversation.
    #[serde(default)]
    pub channel: Option<u32>,
    /// The node's number, for the direct messages exchanged with it.
    #[serde(default)]
    pub node: Option<u32>,
    pub up_to: MessageId,
}

/// What a web page says of itself, to show a web address in a message by:
/// its Open Graph tags, or failing those its title and description. Its
/// image, if it has one small enough, comes within, as a `data:` URL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LinkPreview {
    /// The address asked for.
    pub url: String,
    pub title: Option<String>,
    pub description: Option<String>,
    /// The site's name, as it gives it.
    pub site_name: Option<String>,
    /// Its image, as a `data:` URL.
    pub image: Option<String>,
}

/// A link to add a node or channels from, as the apps share them: a
/// Meshtastic contact (`https://meshtastic.org/v/#…`) or channels
/// (`https://meshtastic.org/e/#…`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Link {
    #[cfg_attr(
        feature = "openapi",
        schema(example = "https://meshtastic.org/v/#CM2rNBISCglDYXNh")
    )]
    pub url: String,
    /// For channels: added to the free slots, or in place of every one.
    #[serde(default)]
    pub mode: LinkMode,
    /// For channels replacing, whether the link's LoRa settings come too:
    /// the radio reboots, and hears only those on them.
    #[serde(default)]
    pub lora: bool,
}

/// How a link's channels go to the radio.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum LinkMode {
    /// To the free slots, those the radio has left out.
    #[default]
    Add,
    /// In place of every one: the first the primary, the slots left over
    /// emptied.
    Replace,
}

/// What a link holds, read before anything is added from it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LinkContents {
    /// A node, as its node info says it.
    Contact {
        node: u32,
        /// `!` and eight hex digits.
        id: String,
        long_name: String,
        short_name: String,
        /// As the protobufs name it.
        hw_model: Option<String>,
        /// Whether it brings its public key, which private messages take.
        key: bool,
        /// Whether the radio knows of it already.
        known: bool,
    },
    /// Channels, each added to a free slot unless the radio has it.
    Channels {
        channels: Vec<LinkChannel>,
        /// How many slots the radio has free.
        free_slots: u32,
        /// The modem preset the link's channels are on, by its name, or
        /// `Custom`; none if it says nothing of it.
        preset: Option<String>,
        /// Whether that, or the region, is not the radio's: the channels
        /// would be heard only by those on the link's settings, which change
        /// only when asked.
        lora_differs: bool,
        /// The region the link's settings are for, as the protobufs name
        /// it; none if it says none.
        region: Option<String>,
        /// Whether the link is meant to replace the radio's channels, as the
        /// apps share a whole configuration, rather than to add to them.
        replaces: bool,
        /// The radio's channels a replacing would take away, by name.
        removed: Vec<String>,
        /// The radio's LoRa settings as the link's would leave them: its
        /// region, if it says one, and its modem; the rest as they are.
        /// None if it says nothing of them.
        #[serde(default)]
        lora: Option<LoraSettings>,
    },
}

/// A channel a link holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LinkChannel {
    /// Its name; an unnamed one by its preset's.
    pub name: String,
    pub key: ChannelKey,
    /// Whether the radio has it already, name and key.
    pub present: bool,
}

/// A MeshCore radio's own settings: what it advertises, where, and how it
/// transmits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MeshcoreSettings {
    /// What it advertises itself as: up to 31 bytes.
    #[cfg_attr(feature = "openapi", schema(example = "Casa"))]
    pub name: String,
    /// Where it says it is; none for nowhere.
    pub position: Option<MeshcorePosition>,
    /// In kHz: 150000 to 2500000.
    #[cfg_attr(feature = "openapi", schema(example = 869618))]
    pub frequency: u32,
    /// In Hz: 7000 to 500000.
    #[cfg_attr(feature = "openapi", schema(example = 62500))]
    pub bandwidth: u32,
    /// 5 to 12.
    #[cfg_attr(feature = "openapi", schema(example = 8))]
    pub spreading_factor: u8,
    /// 5 to 8.
    #[cfg_attr(feature = "openapi", schema(example = 8))]
    pub coding_rate: u8,
    /// In dBm: -9 to `max_tx_power`.
    #[cfg_attr(feature = "openapi", schema(example = 22))]
    pub tx_power: i8,
    /// The most its board allows, in dBm; read only.
    #[serde(default)]
    pub max_tx_power: u8,
    /// Whether it repeats what it hears as well; none on firmware without
    /// it. Only on 433.000, 869.495 or 918.000 MHz.
    pub repeat: Option<bool>,
    /// Whether nodes heard advertising are added to its contacts only by
    /// hand.
    pub manual_add_contacts: bool,
    /// Whether its adverts say where it is.
    pub share_position: bool,
    /// Who it answers telemetry to.
    pub telemetry: MeshcoreTelemetry,
    /// Whether it sends its acknowledgements more than once.
    pub multi_acks: bool,
    /// How many bytes each hop's hash takes in what it sends: 1 to 3. More
    /// tell repeaters apart better, and make each hop longer. None on
    /// firmware without it.
    #[serde(default)]
    pub path_hash_bytes: Option<u8>,
    /// The region what it floods is scoped to, by its name (without `#`),
    /// heard only by the repeaters that serve it; none floods everywhere.
    #[serde(default)]
    pub default_scope: Option<String>,
    /// Whether its firmware has a default scope; read only.
    #[serde(default)]
    pub scopes: bool,
    /// Which nodes it adds to its contacts by itself; none on firmware
    /// without it.
    #[serde(default)]
    pub auto_add: Option<MeshcoreAutoAdd>,
    /// How it paces what it passes on; none on firmware without it.
    #[serde(default)]
    pub tuning: Option<MeshcoreTuning>,
    /// The frequencies it can repeat on, in kHz, both ends included; read
    /// only.
    #[serde(default)]
    pub repeat_frequencies: Vec<MeshcoreFrequencies>,
    /// Whether its GPS is on: then it, not `position`, says where the radio
    /// is. None on a radio with no GPS, or firmware without it.
    #[serde(default)]
    pub gps: Option<bool>,
    /// From here on, what only its console tells and takes, on firmware
    /// with it (protocol 14 on): each none where it does not, before then
    /// or on a board without it.
    ///
    /// How long it waits before passing on what is flooded, as a factor of
    /// its airtime: 0 to 2.
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(example = 0.5))]
    pub tx_delay: Option<f64>,
    /// The same for what is sent directly: 0 to 2.
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(example = 0.3))]
    pub direct_tx_delay: Option<f64>,
    /// Whether it listens for others sending before it sends (channel
    /// activity detection).
    #[serde(default)]
    pub cad: Option<bool>,
    /// How loud, in dB over its noise floor, what it hears has to be for it
    /// to wait before sending; 0, it never waits for it.
    #[serde(default)]
    pub interference: Option<u8>,
    /// How often its receiver's gain is set again, in seconds, in fours up
    /// to 1020; 0, never.
    #[serde(default)]
    pub agc_reset: Option<u16>,
    /// Whether its receiver's boosted gain is on, where its radio has it.
    #[serde(default)]
    pub rx_gain: Option<bool>,
    /// How often its GPS looks for where it is, in seconds; 0, all the
    /// time. Only with a GPS.
    #[serde(default)]
    pub gps_period: Option<u32>,
    /// How long its GPS looks the first time before it gives up, in
    /// seconds, up to a day; 0, for as long as it takes. Only with a GPS.
    #[serde(default)]
    pub gps_first_fix: Option<u32>,
    /// Whether its buzzer sounds; only on a board with one.
    #[serde(default)]
    pub buzzer: Option<bool>,
    /// What its battery's reading is multiplied by, to correct it: 0 to
    /// 10, 0 for its board's own. Only where its board lets it be set.
    #[serde(default)]
    pub adc_multiplier: Option<f64>,
    /// Its Bluetooth, which only a radio built with it uses: the name it is
    /// seen by and the PIN it pairs with.
    #[serde(default)]
    pub bluetooth: Option<MeshcoreBluetooth>,
}

/// A MeshCore radio's Bluetooth: what it is seen by, and the PIN it pairs
/// with. Changed, the name is so once the radio starts again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MeshcoreBluetooth {
    /// Up to 31 bytes, none of `[ ] \ : , ? *`; empty, the one made of its
    /// name.
    #[cfg_attr(feature = "openapi", schema(example = "MeshCore-Casa"))]
    pub name: String,
    /// Six digits; 0 for the one it is built with.
    #[cfg_attr(feature = "openapi", schema(example = 123456))]
    pub pin: u32,
}

/// A MeshCore radio's Wi-Fi, on firmware built with it (from 1.18.0, its
/// console's commands): the network it joins, and then takes companions
/// on, by TCP on port 5000. Changed, it is so once the radio starts again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MeshcoreWifi {
    /// Whether it joins it, with a network to join.
    pub enabled: bool,
    /// The network: the one set, or the one it was built with; none if
    /// neither.
    #[cfg_attr(feature = "openapi", schema(example = "Casa"))]
    pub ssid: Option<String>,
    /// Whether it has joined it now.
    pub connected: bool,
    /// Its address there, when it has.
    #[cfg_attr(feature = "openapi", schema(example = "192.168.1.50"))]
    pub ip: Option<String>,
}

/// What changes of a MeshCore radio's Wi-Fi: each left out stays as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MeshcoreWifiChange {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// Up to 32 bytes. Empty, the network and its password are both
    /// forgotten, and the one it was built with, if any, is joined.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssid: Option<String>,
    /// Up to 63 bytes; empty, none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    /// Whether it starts again then, for the change to be: its link drops
    /// a moment, and for good if it was over the Wi-Fi changed.
    #[serde(default)]
    pub reboot: bool,
}

/// A MeshCore radio's Wi-Fi password, asked for on its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MeshcoreWifiPassword {
    pub password: String,
}

/// A line of a Meshtastic radio's own log, as it sent it by syslog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LogLine {
    /// When it came, in seconds since the epoch: the radio sends no time of
    /// its own, only how long it has been on.
    pub at: i64,
    /// As a log record's: `CRITICAL`, `ERROR`, `WARNING`, `INFO` or `DEBUG`.
    pub level: String,
    /// The part of the firmware that said it, its thread: `Router`,
    /// `Power`…
    pub source: String,
    /// What it said, in its firmware's own words, in English.
    pub text: String,
}

/// How a Meshtastic radio's log reaches meshctl.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum RadioLogState {
    /// It is not asked for; or it was, and something set the radio
    /// otherwise since: to send it elsewhere by syslog, or its debug logs
    /// off. meshctl then forgets it was asked, a while later.
    Off,
    /// The radio is set to send it here, and has sent nothing for a while:
    /// it may still be starting again.
    Waiting,
    /// It comes.
    Receiving,
}

/// How a Meshtastic radio sends meshctl its log, as meshctl reaches it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum RadioLogWay {
    /// By syslog, over its Wi-Fi or Ethernet: a radio reached over the
    /// network, whose API never sends it there.
    Syslog,
    /// On its link to meshctl, its debug logs on: a radio plugged in, by
    /// serial or USB.
    Api,
    /// By Bluetooth, its debug logs on: a radio reached by the app's
    /// Bluetooth, on a characteristic of its own.
    Bluetooth,
}

/// A Meshtastic radio's log, as meshctl takes it by syslog, and where the
/// radio sends it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RadioLog {
    pub state: RadioLogState,
    /// How: as it was taken, or as it would be.
    pub way: RadioLogWay,
    /// Whether the radio can send it so: by syslog, only with Wi-Fi or
    /// Ethernet.
    pub possible: bool,
    /// By syslog, where the radio sends it now, as its settings say: none
    /// if nowhere, or if they are not known, the radio not connected.
    pub sends_to: Option<String>,
    /// Where meshctl has the radio send it, `host:port`: this daemon, as the
    /// radio reaches it. None if that is not known.
    pub ours: Option<String>,
    /// Where the radio sent it before meshctl took it, which meshctl passes
    /// it on to, and puts back once no longer asked to take it. None if
    /// nowhere, or if not taken.
    pub before: Option<String>,
    /// What it said, the oldest first: those kept, in memory only.
    pub lines: Vec<LogLine>,
    /// By syslog, taken: the UDP port meshctl was given to listen on, as it
    /// cannot, something else on its machine having it. It tries again
    /// every so often.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port_busy: Option<u16>,
}

/// Whether meshctl is to take a Meshtastic radio's log: the radio is set to
/// send it, by syslog here or on its link with its debug logs on, or as it
/// was before, and starts again either way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RadioLogChange {
    pub enabled: bool,
}

/// The regions a MeshCore radio's repeaters and rooms said they repeat on,
/// each as it last said; and whether it is asking them now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MeshcoreRegions {
    /// Whether it is asking them now, one at a time.
    pub searching: bool,
    /// How many are still to be asked in the search going on.
    pub left: u32,
    /// Each region said, the most served nearby first.
    pub regions: Vec<MeshcoreRegion>,
    /// How many repeat floods with no region, and how many of those it
    /// hears straight.
    pub unscoped: u32,
    pub unscoped_direct: u32,
    /// Each repeater or room that answered, as it last did.
    pub repeaters: Vec<MeshcoreRepeaterRegions>,
    /// The regions added by hand, without `#`, as they were added: to
    /// flood in one no repeater heard said, as one may hear the radio and
    /// not be heard by it. Some may be among those said too.
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(example = json!(["ourense"])))]
    pub manual: Vec<String>,
}

/// The regions added by hand to a MeshCore radio, each without `#`: all of
/// them, those not here taken away.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MeshcoreManualRegions {
    #[cfg_attr(feature = "openapi", schema(example = json!(["ourense", "lugo"])))]
    pub regions: Vec<String>,
}

/// A region, and how many repeaters serve it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MeshcoreRegion {
    /// Without `#`.
    #[cfg_attr(feature = "openapi", schema(example = "galicia"))]
    pub name: String,
    pub repeaters: u32,
    /// Those of them the radio hears straight, which are what anything it
    /// floods reaches first.
    pub direct: u32,
}

/// What a repeater or room said of its regions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MeshcoreRepeaterRegions {
    pub node: u32,
    pub name: Option<String>,
    /// Hops away, as its path says; none if no path is known now.
    pub hops: Option<u32>,
    pub regions: Vec<String>,
    pub unscoped: bool,
    /// When it answered, in seconds since the epoch.
    pub answered_at: i64,
}

/// Which nodes heard advertising a MeshCore radio adds by itself. While
/// `manual_add_contacts` is off it adds every kind; on, only those here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MeshcoreAutoAdd {
    pub companions: bool,
    pub repeaters: bool,
    pub rooms: bool,
    pub sensors: bool,
    /// Whether, full, it overwrites the oldest contact that is not a
    /// favourite.
    pub overwrite_oldest: bool,
    /// Up to how many hops away: 0 only those heard straight, up to 63;
    /// none for any.
    pub max_hops: Option<u8>,
}

/// How a MeshCore radio paces what it passes on.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MeshcoreTuning {
    /// The base of how long it waits before passing on what it hears: 0
    /// to 20.
    #[cfg_attr(feature = "openapi", schema(example = 0.0))]
    pub rx_delay: f64,
    /// How much of the air it leaves free after sending, against what it
    /// took: 0 to 9.
    #[cfg_attr(feature = "openapi", schema(example = 1.0))]
    pub airtime_factor: f64,
}

/// A range of frequencies, in kHz, both ends included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MeshcoreFrequencies {
    pub from: u32,
    pub to: u32,
}

/// A MeshCore radio's channels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MeshcoreChannels {
    /// How many slots it has, set or not.
    pub slots: u32,
    /// Those set, in slot order.
    pub channels: Vec<MeshcoreChannel>,
}

/// A MeshCore radio's channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MeshcoreChannel {
    pub index: u32,
    #[cfg_attr(feature = "openapi", schema(example = "galicia"))]
    pub name: String,
    pub kind: MeshcoreChannelKind,
    /// The region what is sent on it floods in, without `#`, or `*` for
    /// none: kept by meshctl, as the radio keeps none per channel. None
    /// for the radio's default.
    #[serde(default)]
    pub scope: Option<String>,
}

/// A MeshCore channel's region, alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MeshcoreChannelScope {
    /// Without `#`, or `*` for none; left out, the radio's default.
    #[cfg_attr(feature = "openapi", schema(example = "galicia"))]
    #[serde(default)]
    pub scope: Option<String>,
}

/// What a MeshCore channel's secret is: the one every radio has, one its
/// name gives, or one of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum MeshcoreChannelKind {
    /// The `Public` channel every MeshCore radio comes with.
    Public,
    /// A `#name`, whose secret is the name's, as the apps make them: anyone
    /// who knows the name is in.
    Hashtag,
    /// One with a secret of its own, to be shared.
    Private,
}

/// A MeshCore channel as it is to be.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MeshcoreChannelChange {
    /// Up to 31 bytes.
    #[cfg_attr(feature = "openapi", schema(example = "#galicia"))]
    pub name: String,
    /// Its secret, 16 bytes in hex. Left out, a `#name` takes its name's,
    /// and any other a new random one; a channel kept by its name keeps
    /// its own.
    #[serde(default)]
    pub secret: Option<String>,
    /// The region what is sent on it floods in, without `#`, or `*` for
    /// none; left out, the radio's default.
    #[serde(default)]
    pub scope: Option<String>,
}

/// To whom a radio says who it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Advert {
    /// Flooded to the whole mesh, rather than to those it hears directly.
    pub flood: bool,
}

/// The nodes a MeshCore radio asks who they are, of those it hears
/// straight: its repeaters, its sensors, or both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Discover {
    pub repeaters: bool,
    pub sensors: bool,
}

/// A discovery sent: its answers come on the event stream as `discovered`,
/// with this tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Discovery {
    pub tag: u32,
}

/// A place, in degrees.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MeshcorePosition {
    #[cfg_attr(feature = "openapi", schema(example = 43.3623))]
    pub latitude: f64,
    #[cfg_attr(feature = "openapi", schema(example = -8.4115))]
    pub longitude: f64,
}

/// Who a MeshCore radio answers each kind of telemetry to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MeshcoreTelemetry {
    /// Its battery and the like.
    pub base: TelemetryShare,
    pub location: TelemetryShare,
    /// Its sensors.
    pub environment: TelemetryShare,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum TelemetryShare {
    Nobody,
    /// The contacts allowed to, each by its own flag.
    Allowed,
    Anyone,
}

/// A MeshCore radio's figures, asked for now: each none if its firmware
/// does not give it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MeshcoreStatus {
    pub battery_mv: Option<u16>,
    /// Its storage, in KB.
    pub storage_used_kb: Option<u32>,
    pub storage_total_kb: Option<u32>,
    /// Since it started, in seconds.
    pub uptime: Option<u32>,
    /// What waits to be sent.
    pub queue: Option<u8>,
    /// What went wrong since its figures were last cleared, a bit each,
    /// as a repeater's status says it; 0 for nothing.
    pub errors: Option<u16>,
    /// In dBm.
    pub noise_floor: Option<i16>,
    pub last_rssi: Option<i8>,
    pub last_snr: Option<f32>,
    /// Seconds spent sending and receiving since it started.
    pub tx_air_secs: Option<u32>,
    pub rx_air_secs: Option<u32>,
    pub packets_received: Option<u32>,
    pub packets_sent: Option<u32>,
    pub sent_flood: Option<u32>,
    pub sent_direct: Option<u32>,
    pub received_flood: Option<u32>,
    pub received_direct: Option<u32>,
    pub receive_errors: Option<u32>,
    /// What its own sensors read: its battery and its microcontroller's
    /// temperature on channel 1, and any sensor of its board on the next.
    #[serde(default)]
    pub sensors: Vec<SensorReading>,
}

/// How a MeshCore radio hears the air right now, alone: light enough to
/// ask every second or two, as its noise floor is measured anew every two.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MeshcoreAir {
    /// In dBm.
    pub noise_floor: i16,
    /// The last packet heard, in dBm.
    pub last_rssi: i8,
    /// The last packet heard, in dB.
    pub last_snr: f32,
    /// Seconds spent sending and receiving since it started.
    pub tx_air_secs: u32,
    pub rx_air_secs: u32,
}

/// How long what meshctl keeps is kept, each in days: `null` for ever.
/// Whatever is left out takes its default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(default)]
pub struct Retention {
    /// The packets heard: the live view, the charts, what answered a
    /// request. Each node's latest of each kind stays, however old, and
    /// the requests and traces go with them.
    #[cfg_attr(feature = "openapi", schema(example = 30, minimum = 1))]
    pub packets: Option<u32>,
    /// The nodes meshctl alone keeps, not heard for so long. Never one the
    /// radio has, nor a favourite, nor one it is not known of yet.
    #[cfg_attr(feature = "openapi", schema(example = 90, minimum = 1))]
    pub nodes: Option<u32>,
    /// The messages, in channels and direct.
    #[cfg_attr(feature = "openapi", schema(example = json!(null), minimum = 1))]
    pub messages: Option<u32>,
}

impl Default for Retention {
    fn default() -> Self {
        Self {
            packets: Some(30),
            nodes: Some(90),
            messages: None,
        }
    }
}

impl Retention {
    /// The longest a time may be, in days: a hundred years.
    pub const LONGEST: u32 = 36_500;

    /// Whether every time is one there can be.
    pub fn valid(&self) -> bool {
        [self.packets, self.nodes, self.messages]
            .into_iter()
            .flatten()
            .all(|days| (1..=Self::LONGEST).contains(&days))
    }
}

/// What meshctl keeps, and how much room it takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Storage {
    /// The database's size, in bytes, room freed and not given back yet
    /// left out.
    pub bytes: u64,
    pub packets: u64,
    /// When the oldest packet kept was heard, in seconds since the epoch.
    pub oldest_packet: Option<i64>,
    pub messages: u64,
    pub nodes: u64,
    /// The messages of channels no radio has any more.
    pub gone_channels: Gone,
    /// The direct messages with nodes meshctl no longer keeps.
    pub gone_directs: Gone,
    /// The room the terrain tiles kept for radio links take, in bytes.
    #[serde(default)]
    pub terrain_bytes: u64,
    /// The room the maps' tiles kept as they are seen take, in bytes.
    #[serde(default)]
    pub map_cache_bytes: u64,
}

/// How much room the maps' tiles kept as they are seen may take: those
/// least lately used go first to make room for others. None at all keeps
/// none: each is fetched when shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MapCache {
    /// In bytes; 0 for none kept.
    #[cfg_attr(feature = "openapi", schema(example = 500_000_000))]
    pub limit_bytes: u64,
}

impl MapCache {
    /// The room until another is set.
    pub const DEFAULT: u64 = 500_000_000;
    /// The most there may be: 100 GB.
    pub const MOST: u64 = 100_000_000_000;
}

impl Default for MapCache {
    fn default() -> Self {
        Self {
            limit_bytes: Self::DEFAULT,
        }
    }
}

/// A part of the world, between two longitudes and two latitudes, in
/// degrees.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MapArea {
    #[cfg_attr(feature = "openapi", schema(example = -9.3))]
    pub west: f64,
    #[cfg_attr(feature = "openapi", schema(example = 41.8))]
    pub south: f64,
    #[cfg_attr(feature = "openapi", schema(example = -6.7))]
    pub east: f64,
    #[cfg_attr(feature = "openapi", schema(example = 43.8))]
    pub north: f64,
}

/// A place found by its name, to download its maps.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MapPlace {
    /// Its name in full, as the search gives it.
    pub name: String,
    /// What kind of place it is, as Nominatim says, to tell apart places of
    /// the same name: `city`, `county`, `province`, `state`…
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(example = "province"))]
    pub kind: Option<String>,
    /// What it takes of the world.
    pub area: MapArea,
    /// Its outline, as GeoJSON, simplified; none for a place with no
    /// outline, as a point, or one too large to give.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<Object>))]
    pub outline: Option<serde_json::Value>,
}

/// What a zone's download would be: as detailed as fits in what one
/// download may take, which is no more than OpenFreeMap lets one take.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MapZonePlan {
    /// The most detailed zoom downloaded, as fits; up to 14, the most
    /// there is.
    pub max_zoom: u8,
    /// The tiles it takes.
    pub tiles: u32,
    /// Whether it is less detailed than the most there is, to fit.
    pub lowered: bool,
    /// Whether it fits at all: a zone too large does not even at the least
    /// detail downloaded.
    pub fits: bool,
}

impl MapZonePlan {
    /// The most tiles a download may take, as OpenFreeMap lets one take.
    pub const MOST_TILES: u32 = 3_000;
    /// The most room a download may take, as OpenFreeMap lets one take.
    pub const MOST_BYTES: u64 = 50_000_000;
    /// The most detailed zoom there is.
    pub const MOST_ZOOM: u8 = 14;
    /// The least detailed a zone is downloaded with: less is not worth a
    /// zone, as nothing would be seen nearer.
    pub const LEAST_ZOOM: u8 = 10;
}

/// A zone that could be downloaded, to know what it would be.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MapZoneDraft {
    pub area: MapArea,
    /// Its shape, if not all of its area: rings of points, as `[lon, lat]`,
    /// each closed by going back to its first; only the tiles they take are
    /// downloaded. Its area is then theirs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<Vec<Vec<Vec<f64>>>>))]
    pub shape: Option<Vec<Vec<[f64; 2]>>>,
}

/// A zone to download, as asked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MapZoneAsk {
    #[cfg_attr(feature = "openapi", schema(example = "A Coruña"))]
    pub name: String,
    pub area: MapArea,
    /// Its shape, if not all of its area: rings of points, as `[lon, lat]`,
    /// each closed by going back to its first; only the tiles they take are
    /// downloaded. Its area is then theirs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<Vec<Vec<Vec<f64>>>>))]
    pub shape: Option<Vec<Vec<[f64; 2]>>>,
}

/// Where a zone's download is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub enum MapZoneState {
    /// Being downloaded.
    Downloading,
    /// Downloaded in full.
    Ready,
    /// Stopped before the end: it took more room than one download may,
    /// or it was stopped as meshctl stopped. What was downloaded is shown.
    Incomplete,
    /// Stopped before the end, its source not reached. What was downloaded
    /// is shown.
    Failed,
}

/// A part of the world whose vector maps are downloaded, to be seen with
/// no connection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MapZone {
    pub id: u32,
    pub name: String,
    pub area: MapArea,
    /// Its shape, if not all of its area: rings of points, as `[lon, lat]`,
    /// each closed by going back to its first; only the tiles they take are
    /// downloaded. Its area is then theirs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<Vec<Vec<Vec<f64>>>>))]
    pub shape: Option<Vec<Vec<[f64; 2]>>>,
    /// The most detailed zoom to download.
    pub max_zoom: u8,
    /// The most detailed zoom downloaded in full, the least detail first:
    /// below the most for a download stopped short, as of the last one;
    /// none if not even the least detail was.
    #[serde(default)]
    pub reached_zoom: Option<u8>,
    pub state: MapZoneState,
    /// Its tiles downloaded, of all it takes.
    pub done: u32,
    pub tiles: u32,
    /// The room it takes, in bytes.
    pub bytes: u64,
    /// When it was first downloaded, and last, in seconds since the epoch.
    pub created_at: i64,
    pub updated_at: i64,
}

/// Conversations left behind, and their messages.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Gone {
    pub conversations: u64,
    pub messages: u64,
}

/// What a cleaning took away.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Cleaned {
    pub packets: u64,
    pub nodes: u64,
    pub messages: u64,
    /// The room given back, in bytes.
    pub bytes: u64,
}

/// An emoji picked in the interface, to count among the most used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct EmojiUsed {
    #[cfg_attr(feature = "openapi", schema(example = "👍"))]
    pub emoji: String,
}

/// How to share a radio's own node with others: a link its kind's apps
/// open, in a QR or as text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Contact {
    /// For Meshtastic, `https://meshtastic.org/v/#` and the contact; for
    /// MeshCore, `meshcore://contact/add` with its name, key and kind.
    #[cfg_attr(
        feature = "openapi",
        schema(example = "https://meshtastic.org/v/#CM2rNBISCglDYXNh")
    )]
    pub url: String,
}

/// A modem preset's name as the firmware gives it to an unnamed channel, in
/// any slot: `LONG_FAST` is LongFast. Every client names such a channel so.
pub fn preset_name(preset: &str) -> String {
    match preset {
        "LONG_MODERATE" => return "LongMod".to_owned(),
        // One the firmware has no name for.
        "VERY_LONG_SLOW" => return "Invalid".to_owned(),
        _ => {}
    }
    preset
        .split('_')
        .map(|word| {
            let mut chars = word.chars();
            chars.next().map_or_else(String::new, |first| {
                first
                    .to_uppercase()
                    .chain(chars.flat_map(char::to_lowercase))
                    .collect()
            })
        })
        .collect()
}

/// What an unnamed channel goes by on a radio with this modem preset, or
/// with none, on custom LoRa settings: `Custom`.
pub fn unnamed_channel(modem_preset: Option<&str>) -> String {
    modem_preset.map_or_else(|| "Custom".to_owned(), preset_name)
}

/// The radio meshctl is connected to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LocalNode {
    /// Its node number.
    #[cfg_attr(feature = "openapi", schema(example = 825_542_997))]
    pub num: u32,
    /// Its node id, `!` and eight hex digits.
    #[cfg_attr(feature = "openapi", schema(example = "!3134c955"))]
    pub id: String,
    #[cfg_attr(feature = "openapi", schema(example = "2.8.2.d5f1619"))]
    pub firmware_version: Option<String>,
    /// Its hardware model, as the protobufs name it.
    #[cfg_attr(feature = "openapi", schema(example = "HELTEC_V3"))]
    pub hw_model: Option<String>,
    /// Its device role, as the protobufs name it.
    #[cfg_attr(feature = "openapi", schema(example = "CLIENT_BASE"))]
    pub role: Option<String>,
    /// Its LoRa region, as the protobufs name it.
    #[cfg_attr(feature = "openapi", schema(example = "EU_868"))]
    pub region: Option<String>,
    /// Its modem preset, as the protobufs name it, or none if it uses custom
    /// LoRa settings.
    #[cfg_attr(feature = "openapi", schema(example = "LONG_FAST"))]
    pub modem_preset: Option<String>,
    /// How many hops what it sends goes at most, as its LoRa settings say;
    /// none while they are not known, as with it not connected.
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(example = 3))]
    pub hop_limit: Option<u32>,
}

/// A channel configured on the radio. Its key is never sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Channel {
    /// Its slot on the radio, 0 to 7.
    pub index: u32,
    /// Its name. Empty for a primary channel that takes the modem preset's.
    #[cfg_attr(feature = "openapi", schema(example = "Galicia"))]
    pub name: String,
    /// `PRIMARY`, `SECONDARY` or `DISABLED`.
    #[cfg_attr(feature = "openapi", schema(example = "SECONDARY"))]
    pub role: String,
    /// How precisely the radio shares its position on it, in bits, as the
    /// firmware will round it: 0 for not at all, as on any MeshCore
    /// channel. A direct message's is the primary's.
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(example = 13))]
    pub position_precision: u32,
}

/// Where a node says it is.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Position {
    /// Degrees north.
    #[cfg_attr(feature = "openapi", schema(example = 43.3623))]
    pub latitude: f64,
    /// Degrees east.
    #[cfg_attr(feature = "openapi", schema(example = -8.4115))]
    pub longitude: f64,
    /// Metres above sea level.
    pub altitude: Option<i32>,
    /// How far, in metres, it may be from where the node is, when the node
    /// shares it rounded, as most do; none when it is exact or does not say.
    #[cfg_attr(feature = "openapi", schema(example = 2918))]
    pub radius: Option<u32>,
    /// How the node came by it, when it says.
    pub source: Option<PositionSource>,
}

impl Position {
    /// How near 0, 0 a position has to be, in degrees on each axis, to be
    /// doubted: open sea, far from any mesh, and wider than a cell of the
    /// coarsest precision a channel shares positions with.
    pub const NOWHERE: f64 = 1.0;

    /// Whether it is likely no place at all: a node with no fix, or set up
    /// wrong, says 0, 0, and rounded to its precision it reads as the middle
    /// of the cell 0, 0 falls in, a little off it.
    pub fn doubtful(&self) -> bool {
        self.latitude.abs() < Self::NOWHERE && self.longitude.abs() < Self::NOWHERE
    }
}

/// How a node came by its position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum PositionSource {
    /// Set by hand, as a fixed position.
    Manual,
    /// From its own GPS.
    Internal,
    /// From a GPS outside it: a phone, say.
    External,
}

/// A MeshCore radio's route to a node: the repeaters a message to it goes
/// through, in order from the radio out, each by the start of its public
/// key. The radio learns one as it hears back, or is given one by hand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NodeRoute {
    /// How many bytes of a repeater's key each hop is: 1, 2 or 3. More
    /// tell repeaters apart better, and need firmware that knows of them
    /// all along the way.
    #[cfg_attr(feature = "openapi", schema(minimum = 1, maximum = 3, example = 1))]
    pub hash_size: u8,
    /// Each hop, its hash in hex, two digits a byte; none, straight to it.
    /// No more than 64 bytes in all.
    #[cfg_attr(feature = "openapi", schema(example = json!(["a3", "7f"])))]
    pub hops: Vec<String>,
}

/// A node of the mesh, as heard from the radio.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Node {
    #[cfg_attr(feature = "openapi", schema(example = 2_429_395_573_u32))]
    pub num: u32,
    #[cfg_attr(feature = "openapi", schema(example = "!90cda275"))]
    pub id: String,
    #[cfg_attr(feature = "openapi", schema(example = "StaLocaia"))]
    pub long_name: Option<String>,
    #[cfg_attr(feature = "openapi", schema(example = "stlo"))]
    pub short_name: Option<String>,
    /// Its hardware model, as the protobufs name it.
    #[cfg_attr(feature = "openapi", schema(example = "RAK4631"))]
    pub hw_model: Option<String>,
    /// Its device role, as the protobufs name it.
    #[cfg_attr(feature = "openapi", schema(example = "ROUTER"))]
    pub role: Option<String>,
    /// Its public key, in base64, when known. Meshtastic sends a node what
    /// is for it alone (but node info, positions and traceroutes) encrypted
    /// to this key, whatever the channel; MeshCore names nodes by it.
    #[cfg_attr(
        feature = "openapi",
        schema(example = "K3xOcv5PxFq1aGv0Yd0m9q8tYp2bR8sWkVc4nZ1uJ0E=")
    )]
    pub public_key: Option<String>,
    /// Whether its owner is a licensed radio amateur, who sends nothing
    /// encrypted and is sent nothing encrypted either.
    pub licensed: bool,
    /// Whether it tells that nobody reads messages sent to it, as a
    /// repeater or a sensor of the mesh's own: they can be sent all the same.
    pub unmessagable: bool,
    pub position: Option<Position>,
    /// Where it says it is when that is likely nowhere, near 0, 0 (see
    /// [`Position::doubtful`]): kept apart, off the map, its `position` none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doubtful_position: Option<Position>,
    /// When it was last heard, in seconds since the epoch.
    pub last_heard: Option<u32>,
    /// Signal to noise ratio of the last packet heard straight from it, in dB.
    pub snr: Option<f32>,
    /// Received signal strength of the last packet heard from it, in dBm.
    pub rssi: Option<i32>,
    /// How many hops away it was last heard. On MeshCore, the hops of the
    /// path the radio knows to it, its route.
    pub hops_away: Option<u32>,
    /// On MeshCore, how many hops its latest advert came through, the fewest
    /// of its copies: how far it is heard from, which is no route to it. Of
    /// one with no route known, the most there is to say how far it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub advert_hops: Option<u32>,
    /// On MeshCore, the route the radio keeps to it, which `hops_away`
    /// counts: none when it knows none, and floods to find one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<NodeRoute>,
    /// Whether it was last heard through MQTT rather than over the air.
    pub via_mqtt: bool,
    /// Whether it is a favorite on the radio.
    pub favorite: bool,
    /// Whether nothing it sends is taken: a Meshtastic radio drops it; on
    /// MeshCore, whose radios know of no such thing, meshctl leaves its
    /// messages out, direct or in a channel.
    #[serde(default)]
    pub ignored: bool,
    /// Whether a Meshtastic radio stays silent, its buzzer and screen, as it
    /// writes to it.
    #[serde(default)]
    pub muted: bool,
    /// Battery level, in percent; over 100 means it is powered.
    pub battery_level: Option<u32>,
    /// Battery voltage, in volts.
    pub voltage: Option<f32>,
    /// How busy it hears the channel, as a percentage of the time.
    pub channel_utilization: Option<f32>,
    /// Whether the radio has it in its own list (`false`: meshctl alone
    /// keeps it, as heard before). None until the radio has been read in
    /// full since meshctl started, as only then is it known.
    #[serde(default)]
    pub on_radio: Option<bool>,
    /// What it says of itself, as it last sent it (`NODE_STATUS_APP`); the
    /// radio's own, as its settings have it.
    #[serde(default)]
    pub status: Option<String>,
    /// When it said it, in seconds since the epoch; none for the radio's own.
    #[serde(default)]
    pub status_at: Option<u32>,
}

/// What a node last told of each kind, as the radio heard it: whether it
/// sent it of its own accord or answering a request. None of a kind it
/// never sent, or not since it was last heard of.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NodeLatest {
    /// Who it is.
    pub node_info: Option<Packet>,
    pub position: Option<Packet>,
    /// Its battery, voltage, how busy it hears the channel, how much it
    /// sends and how long it has been on.
    pub device: Option<Packet>,
    /// What its environment sensors read.
    pub environment: Option<Packet>,
    /// What its power sensors read.
    pub power: Option<Packet>,
    /// How it sees the mesh: nodes online, packets, noise.
    pub local_stats: Option<Packet>,
    /// The nodes it hears directly.
    pub neighbors: Option<Packet>,
}

/// A node's telemetry over a while, as series of points to chart: what it
/// sent of its own accord or answering, and the signal it was heard at.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NodeTelemetry {
    /// When the oldest point the node has is, of any series and however long
    /// ago, in seconds since the epoch: how far back there is to look. None
    /// when it has none.
    pub oldest: Option<i64>,
    /// Each measure with any point in the while, in no particular order.
    pub series: Vec<TelemetrySeries>,
}

/// One measure over a while, the oldest point first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TelemetrySeries {
    /// What it measures, as its kind and its field in the protobufs say it:
    /// `device.battery_level`, `environment.temperature`,
    /// `power.ch1_voltage`; `signal.snr` and `signal.rssi` for how the radio
    /// heard it directly, and `signal.hops` for how many hops each packet
    /// took, only when any took more than none.
    #[cfg_attr(feature = "openapi", schema(example = "device.voltage"))]
    pub metric: String,
    /// At most a few hundred: a long while's are averaged into as many.
    pub points: Vec<TelemetryPoint>,
}

/// A value at a time, in seconds since the epoch.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TelemetryPoint {
    pub at: i64,
    pub value: f64,
}

/// How many of a history were forgotten.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Forgotten {
    pub count: u64,
}

/// Whether a node is to be a favourite of the radio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NodeFavorite {
    pub favorite: bool,
}

/// Whether a node is to be ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NodeIgnored {
    pub ignored: bool,
}

/// Whether the radio is to stay silent as a node writes to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NodeMuted {
    pub muted: bool,
}

/// Something amiss with a node, found in what it sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NodeCheck {
    /// Its public key is the same as that of other nodes heard in the latest
    /// week: each of them can read what is sent to the others alone. It
    /// happens with radios that came with the same key, or whose settings
    /// were copied from another; making a new key on the node ends it.
    PublicKeyShared {
        /// The other nodes' numbers, the most recently heard first.
        nodes: Vec<u32>,
    },
    /// Its latest node info carries more than one public key. Either two
    /// radios share its id, or the key was made anew, as on reflashing it:
    /// until the others take the new one, what is sent to it fails. A copy
    /// damaged on the air is not taken for another key.
    PublicKeyConflict {
        /// The keys, in base64, the latest first.
        keys: Vec<String>,
    },
    /// Its latest node info names more than one hardware model: either two
    /// radios share its id, or the radio was replaced.
    HardwareChanged {
        /// As the protobufs name them.
        models: Vec<String>,
    },
}

/// How a message is identified in the API.
pub type MessageId = i64;

/// The node number that stands for everyone: what a channel message is
/// addressed to.
pub const BROADCAST: u32 = 0xffff_ffff;

/// Where a message sent is at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum MessageStatus {
    /// Heard from someone else.
    Received,
    /// Waiting its turn in meshctl, not handed to the radio yet: a radio
    /// takes one message after another, and a Meshtastic one drops a text
    /// sent within 2 s of the last.
    Queued,
    /// Handed to the radio, with no answer yet; or, on a Meshtastic channel,
    /// back from the MQTT broker only (`via_mqtt`).
    Sending,
    /// Heard relayed by another node, which for a channel message is as far
    /// as anyone can tell: by radio, on a Meshtastic channel.
    Sent,
    /// Acknowledged by the node it was sent to.
    Delivered,
    /// The radio gave up on it; `error` says why.
    Failed,
}

/// A text message, heard or sent; or a position, sent to a conversation or
/// to the radio.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Message {
    pub id: MessageId,
    /// The packet's id on the mesh, which replies and reactions refer to.
    pub packet_id: u32,
    /// The node it came from; 0 when that is not known, as for a MeshCore
    /// channel message whose sender's name is no contact's.
    pub from: u32,
    /// The sender's name as the message itself gives it: on MeshCore
    /// channels, the only thing that says who wrote.
    pub sender_name: Option<String>,
    /// [`BROADCAST`] (4294967295) for a channel message, a node for a direct
    /// one.
    pub to: u32,
    /// The channel's slot on the radio.
    pub channel: u32,
    pub text: String,
    /// When it was heard or sent, in seconds since the epoch.
    pub at: i64,
    /// Whether this radio sent it: from meshctl, or from another client of
    /// the same radio.
    pub outgoing: bool,
    pub status: MessageStatus,
    /// Why it failed, as the protobufs name it.
    #[cfg_attr(feature = "openapi", schema(example = "MAX_RETRANSMIT"))]
    pub error: Option<String>,
    /// The packet it answers, if any.
    pub reply_id: Option<u32>,
    /// Whether it is a reaction (an emoji) to `reply_id`.
    pub emoji: bool,
    pub snr: Option<f32>,
    pub rssi: Option<i32>,
    pub hops_away: Option<u32>,
    /// Heard through MQTT; for one of ours, got by someone through MQTT, as
    /// its radio heard back: on a channel, anyone there; a direct message,
    /// the one it went to. A Meshtastic channel message got so and by no
    /// radio stays `sending`, then `failed` if no radio passes it on.
    pub via_mqtt: bool,
    /// The region it went flooded in, without `#`: sent scoped to one from
    /// meshctl, or heard in one through a MeshCore radio; `?` for a region
    /// whose key is not known; none otherwise.
    #[serde(default)]
    pub scope: Option<String>,
    /// How many copies of it a MeshCore radio heard: each by a way of its
    /// own, as its routes tell.
    #[serde(default)]
    pub heard: u32,
    /// When its sender says it sent it, by its clock, in seconds since the
    /// epoch: on MeshCore, where replies and reactions name a message by it.
    #[serde(default)]
    pub sent_at: Option<i64>,
    /// How many repeaters it was heard through, each once whatever copies
    /// went through it: for one of ours on a MeshCore channel, which nothing
    /// acknowledges, how it is known to have gone out.
    #[serde(default)]
    pub repeaters: u32,
    /// Who wrote it, for a MeshCore room's post, which comes from the room:
    /// the node its author's key starts with, known or not.
    #[serde(default)]
    pub author: Option<u32>,
    /// Where its sender is, for a position rather than a text: as it went,
    /// rounded as its channel shares positions, `radius` saying how far off
    /// it may be. Its text is then empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<Position>,
}

/// What a MeshCore room let the radio in as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum NodeAccess {
    /// A guest: in a room, reads its posts and cannot post, with no password
    /// or a wrong one where it lets them in; on a repeater or a sensor, is
    /// told the basics.
    ReadOnly,
    /// In a room, reads and posts, with its password.
    ReadWrite,
    /// With its admin's password.
    Admin,
}

/// The radio's login to a MeshCore node: a room, which sends its posts only
/// to those logged in, or a repeater or a sensor, which tell only them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NodeLogin {
    /// What it was let in as since the radio last connected; none if it has
    /// not logged in since. A node forgets those it cannot reach, and a
    /// guest when it restarts: when it stops answering, log in again.
    pub access: Option<NodeAccess>,
    /// When it logged in, in seconds since the epoch.
    pub at: Option<i64>,
    /// Whether a password is kept for it, which a login with none uses.
    pub remembered: bool,
}

/// What a contact may ask a MeshCore radio for of its telemetry, kept by the
/// radio with the contact. Each counts for a kind the radio shares with
/// `allowed` contacts only (its settings' `telemetry`): with `anyone`,
/// everyone may ask; with `nobody`, no one. Without `base`, the radio
/// answers nothing at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TelemetryAccess {
    /// Its battery and voltage.
    pub base: bool,
    /// Where it is.
    pub location: bool,
    /// What its sensors read.
    pub environment: bool,
    /// That it may run commands on the radio's console from the mesh, as
    /// its settings: firmware 1.19 on. Without it, its commands are ignored.
    #[serde(default)]
    pub console: bool,
}

/// A MeshCore repeater or sensor followed through a radio: asked to send
/// its telemetry of its own accord each time a reading watched moves further
/// than said, which comes as a [`Request`] of kind `telemetry`, `pushed`.
/// It takes it for an hour at most, from firmware 1.19, and only from one
/// logged in to it to read at least, with its read-only password or its
/// admin's, and with a region to send it in: meshctl logs in with the
/// password kept, and asks again before the hour is up, and whenever the
/// radio connects, as long as it is followed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TelemetryWatch {
    pub node: u32,
    /// How far its battery's voltage has to move, in volts, for it to send
    /// its telemetry again; none, not watched.
    #[cfg_attr(feature = "openapi", schema(example = 0.1))]
    pub voltage: Option<f32>,
    /// How far its temperature has to move, in degrees Celsius; none, not
    /// watched.
    #[cfg_attr(feature = "openapi", schema(example = 1.0))]
    pub temperature: Option<f32>,
    pub state: WatchState,
    /// Until when it sends it, as it last took it, in seconds since the
    /// epoch: meshctl asks again before.
    pub until: Option<i64>,
    /// The region it sends it in, as it said.
    pub scope: Option<String>,
}

/// How following a node's telemetry goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum WatchState {
    /// Not asked yet: the radio is not connected, or is about to.
    Waiting,
    /// Asked, and waiting for its answer.
    Asking,
    /// It took it, and sends its telemetry as its readings move.
    Following,
    /// It did not take it, as it has no region to send it in: asked again
    /// in an hour.
    NoRegion,
    /// It said nothing: older firmware, or logged in to as a guest, or out
    /// of reach. Asked again in a while.
    Unanswered,
    /// The login it needs failed: no password kept, or a wrong one. Asked
    /// again in a while, or when logged in.
    NoLogin,
}

/// What to watch of a MeshCore node's readings: at least one of them.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TelemetryWatchChange {
    /// How far its battery's voltage has to move, in volts: from 0.01 to 5;
    /// none, not watched.
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(example = 0.1))]
    pub voltage: Option<f32>,
    /// How far its temperature has to move, in degrees Celsius: from 0.1 to
    /// 50; none, not watched.
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(example = 1.0))]
    pub temperature: Option<f32>,
}

impl TelemetryWatchChange {
    /// Whether it watches something, each within its bounds.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        let voltage = self.voltage.is_none_or(|v| (0.01..=5.0).contains(&v));
        let temperature = self.temperature.is_none_or(|t| (0.1..=50.0).contains(&t));
        (self.voltage.is_some() || self.temperature.is_some()) && voltage && temperature
    }
}

/// One who may log in to a MeshCore node, and as what.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ListedAccess {
    /// The node its key starts with, known or not.
    pub node: u32,
    pub access: NodeAccess,
    /// The start of its key the node tells, its first six bytes, in hex: to
    /// take it out by.
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(example = "c0ffee123456"))]
    pub key_start: String,
    /// Its bits in the access list, as the firmware keeps them: the lowest
    /// two its role (0 a guest, 1 to read, 2 to read and write, 3 its
    /// admin); a sensor's, 0x40 to be sent its low-priority alerts, 0x80
    /// its high-priority ones.
    #[serde(default)]
    pub bits: u8,
}

/// What a node may log in to a MeshCore node as, put in its access list or
/// changed there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AccessChange {
    /// Its bits, as listed: a role other than a guest's (1 to 3), and a
    /// sensor's alert bits, if any.
    #[cfg_attr(feature = "openapi", schema(example = 2))]
    pub bits: u8,
}

/// The regions a MeshCore repeater or room knows, as a tree under the
/// wildcard `*` (any region, or none): which it floods in, its home, and the
/// one it sends its own in when none is said.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NodeRegions {
    /// Each one, parents before their children.
    pub regions: Vec<NodeRegion>,
    /// Whether it floods packets in no region, as the wildcard is let to.
    pub wildcard_flood: bool,
    /// Its home region, if not the wildcard.
    #[cfg_attr(feature = "openapi", schema(example = "galicia"))]
    pub home: Option<String>,
    /// The region it sends its own packets in, if any.
    pub default: Option<String>,
}

/// A region a MeshCore node knows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NodeRegion {
    /// Its name, as the node says it: with no `#` before, which it drops; a
    /// private one's `$` kept. Up to 30 letters, digits, `-`, `$` or `#`.
    #[cfg_attr(feature = "openapi", schema(example = "coruna"))]
    pub name: String,
    /// The region it is in, none for the wildcard.
    #[cfg_attr(feature = "openapi", schema(example = "galicia"))]
    pub parent: Option<String>,
    /// Whether it floods packets in this region.
    pub flood: bool,
}

/// A command for the console of a MeshCore node the radio is logged in to
/// as its admin, as its firmware's CLI takes them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NewCommand {
    #[cfg_attr(feature = "openapi", schema(example = "ver"))]
    pub command: String,
}

/// What a node's console answered a command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CommandReply {
    #[cfg_attr(feature = "openapi", schema(example = "ver"))]
    pub command: String,
    /// Its answer, none if it said nothing, as to a `reboot`, or it never
    /// came.
    #[cfg_attr(feature = "openapi", schema(example = "v1.10.0 (Build: 20-Nov-2026)"))]
    pub reply: Option<String>,
}

/// A login to a MeshCore room, repeater or sensor.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NewNodeLogin {
    /// Up to 15 bytes, kept for the next login once known to be right; none
    /// for the one kept, or with none kept, as a guest.
    #[serde(default)]
    pub password: Option<String>,
    /// Whether, to a room, unanswered along the path the radio knows, the
    /// path is forgotten and the login flooded once: for one asked for by
    /// someone, not for one made on their behalf, which would flood the
    /// mesh each time a room that is gone is tried.
    #[serde(default)]
    pub search: bool,
}

/// A copy of a message heard, and the way it came.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MessageRoute {
    /// The repeaters it went through, from its sender's side to the radio;
    /// none for one heard straight, or sent along a path.
    pub hops: Vec<RouteHop>,
    /// Whether it was flooded, its path built up as it went.
    pub flooded: bool,
    pub snr: Option<f32>,
    pub rssi: Option<i32>,
    /// The region it came in, without `#`; `?` for one whose key is not
    /// known.
    pub scope: Option<String>,
    /// When it was heard, in seconds since the epoch.
    pub at: i64,
    /// Which of its sender's tries it is a copy of, from 1, as each try at a
    /// direct message goes as a packet of its own: only when copies of more
    /// than one were heard.
    #[serde(default)]
    pub attempt: Option<u32>,
}
/// A repeater on a route: its hash, the nodes it may be, and the one it
/// most likely is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RouteHop {
    /// The start of its public key, in hex: one to three bytes.
    #[cfg_attr(feature = "openapi", schema(example = "1e35"))]
    pub hash: String,
    /// The nodes the radio knows whose key starts so: none, one, or more
    /// than one it cannot tell apart.
    pub nodes: Vec<u32>,
    /// The node it most likely is, as the route as a whole tells: the
    /// nodes that repeat over those that do not, each hop within reach of
    /// the one before, the last one heard by the radio. A guess, not a
    /// certainty; none when it is likely a node the radio does not know.
    #[serde(default)]
    pub likely: Option<u32>,
}

/// A message to send: to a channel, or to a node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NewMessage {
    /// As long as the radio sends whole: up to 200 bytes on Meshtastic; on
    /// MeshCore up to 160, and on a channel 160 less the radio's name and a
    /// `": "`, which it writes in front; a reply in a group, less `@[name]: `
    /// too, whom it answers.
    #[cfg_attr(feature = "openapi", schema(example = "hola"))]
    pub text: String,
    /// The channel's slot, for a channel message.
    #[serde(default)]
    pub channel: Option<u32>,
    /// The node's number, for a direct message.
    #[serde(default)]
    pub node: Option<u32>,
    /// The packet it answers, if any.
    #[serde(default)]
    pub reply_id: Option<u32>,
    /// Whether it is a reaction to `reply_id`, its text an emoji. Not on
    /// MeshCore radios, which have no reactions.
    #[serde(default)]
    pub emoji: bool,
    /// Only on MeshCore radios: the region it floods in, without `#`, or
    /// `*` for none, for this message alone. Left out, its channel's, or
    /// the radio's default.
    #[serde(default)]
    pub scope: Option<String>,
}

/// Where to send where the radio is: a channel, by its slot, or a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PositionShare {
    /// The channel's slot.
    #[serde(default)]
    pub channel: Option<u32>,
    /// The node's number.
    #[serde(default)]
    pub node: Option<u32>,
}

/// Where messages are exchanged: a channel, or a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Peer {
    Channel { channel: u32 },
    Node { node: u32 },
}

/// How the messages found searching go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum SearchOrder {
    /// The newest first.
    #[default]
    Recent,
    /// Those that have the words looked for the most first, as the index
    /// ranks them: in fewer words, more times; the newest first among the
    /// same.
    Relevance,
}

/// A message found searching, and the conversation it is in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MessageHit {
    pub peer: Peer,
    pub message: Message,
}

/// A conversation, and where it was left.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Conversation {
    pub peer: Peer,
    /// The newest message in it, if any.
    pub last: Option<Message>,
    /// How many messages others wrote in it that were not read yet; one's
    /// own and reactions are not counted.
    #[serde(default)]
    pub unread: u32,
    /// The newest message read in it, if any was.
    #[serde(default)]
    pub read_up_to: Option<MessageId>,
    /// Whether it is silenced: its messages are not counted as unread
    /// among the radio's, nor notified of.
    #[serde(default)]
    pub muted: bool,
}

/// A conversation silenced, or no longer: a channel's, by its slot, or a
/// node's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ConversationMute {
    #[serde(default)]
    pub channel: Option<u32>,
    #[serde(default)]
    pub node: Option<u32>,
    pub muted: bool,
}

/// A node on a route, and how well it heard the hop before it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Hop {
    /// None for a relay that could not be told.
    pub node: Option<u32>,
    /// The SNR it heard the hop before it at, in dB. None for the first node
    /// of a route, and where it could not be told.
    pub snr: Option<f32>,
    /// A MeshCore relay's hash, the start of its key in hex, as the route
    /// names it: what tells it when its node cannot be.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(example = "1e35"))]
    pub hash: Option<String>,
    /// Whether its node is guessed: among several with its hash, or the only
    /// one known with one so short that another may have it too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub guess: bool,
}

impl Hop {
    /// A node known for sure, as Meshtastic tells them.
    pub const fn known(node: Option<u32>, snr: Option<f32>) -> Self {
        Self {
            node,
            snr,
            hash: None,
            guess: false,
        }
    }
}

/// What a node can be asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum RequestKind {
    /// Who it is. A node answers once a minute at most.
    NodeInfo,
    /// Where it is, at the precision of the channel asked on. Once in three
    /// minutes at most.
    Position,
    /// Its battery, voltage and how busy the channel is.
    DeviceTelemetry,
    /// What its environment sensors read; only a node with some answers.
    EnvironmentTelemetry,
    /// What its power sensors read; only a node with some answers.
    PowerTelemetry,
    /// How it sees the mesh: nodes online, packets, noise.
    LocalStats,
    /// The nodes it hears directly. Once in three minutes at most, from a
    /// Meshtastic radio; from a MeshCore one, logged in to, as for `status`.
    Neighbors,
    /// The regions a MeshCore repeater or room repeats floods scoped to, and
    /// whether it repeats those scoped to none: with no login, only direct,
    /// so to a node the radio knows a path to.
    Regions,
    /// How a MeshCore repeater or room is doing: its battery, the noise it
    /// hears, its packets, how long it has been up. Logged in to, as a guest
    /// at least, which meshctl does first if it has not since the radio
    /// connected.
    Status,
    /// What a MeshCore node's sensors read: its own to a guest, all to its
    /// admin. Logged in to, as for `status`.
    Telemetry,
    /// What a MeshCore sensor kept of its readings over a time: the lowest,
    /// the highest and the mean of each, over the `seconds` asked. Logged in
    /// to, as for `status`, to read at least. Its own firmware keeps its
    /// battery's voltage alone; others may keep more.
    Series,
    /// Who runs a MeshCore node: its name and what its owner says, and its
    /// firmware when logged in to. Not logged in to since the radio
    /// connected, it goes with no login where its path is known, and comes
    /// with no firmware; with no path known, it logs in as for `status`.
    Owner,
    /// Who may log in to a MeshCore node, and as what: only its admin is
    /// told, logged in to as for `status`, with the password kept.
    AccessList,
    /// A MeshCore repeater, room or sensor pinged, with no login: how long
    /// there and back, and how each end heard the other. It goes a single
    /// hop, and comes back only from one that hears the radio straight and
    /// passes packets on: a repeater, a room or a sensor only when set to.
    /// The route kept to it is left as it was.
    Ping,
    /// The route to a node and back, each hop with the SNR it heard the one
    /// before it at. A Meshtastic radio sends one every thirty seconds at
    /// most, on a channel the node has too; a MeshCore one traces along the
    /// path it keeps, of a hop at least, to a repeater, or to a room or a
    /// sensor set to repeat.
    Traceroute,
    /// The way to a MeshCore node and back, found by a request flooded to
    /// it: each hop by its hash, and the node it most likely is. With no
    /// login to a companion; to a repeater, a room or a sensor, logged in to
    /// as for `status`, as they read requests only from those. A radio that
    /// keeps no path to it takes the one found, as meshctl gives it; one
    /// that keeps one goes on with it.
    Route,
}

impl RequestKind {
    /// The pace the radio sends it at, whoever it is for; none when the
    /// radio sends it whenever asked.
    pub const fn pace(self) -> Option<Pace> {
        match self {
            Self::NodeInfo
            | Self::Neighbors
            | Self::Regions
            | Self::Status
            | Self::Telemetry
            | Self::Owner
            | Self::AccessList
            | Self::Ping
            | Self::Route
            | Self::Series => None,
            Self::Position => Some(Pace::Position),
            Self::Traceroute => Some(Pace::Traceroute),
            Self::DeviceTelemetry
            | Self::EnvironmentTelemetry
            | Self::PowerTelemetry
            | Self::LocalStats => Some(Pace::Telemetry),
        }
    }
}

/// What a radio sends no more often than once in so long, whichever node it
/// is for: the firmware drops what comes sooner without a word, so meshctl
/// does not send it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Pace {
    /// Positions, and asking for them.
    Position,
    /// Telemetry of any kind, and asking for it: device, environment, power
    /// and local stats go at one pace.
    Telemetry,
    Traceroute,
}

impl Pace {
    /// How long, in seconds, the radio takes before it sends the same again.
    pub const fn interval(self) -> i64 {
        match self {
            Self::Position | Self::Telemetry => 10,
            Self::Traceroute => 30,
        }
    }
}

/// How long, in seconds, until a radio sends each kind of paced thing
/// again: 0 when it can now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Waits {
    pub position: i64,
    pub telemetry: i64,
    pub traceroute: i64,
}

impl Waits {
    pub const fn of(&self, pace: Pace) -> i64 {
        match pace {
            Pace::Position => self.position,
            Pace::Telemetry => self.telemetry,
            Pace::Traceroute => self.traceroute,
        }
    }
}

/// Where a request is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum RequestStatus {
    /// Sent, and waiting for the answer.
    Pending,
    Answered,
    /// No answer, and why: `NO_RESPONSE` when the node had nothing to tell,
    /// `TIMEOUT` when nothing came at all, which a node that answered
    /// recently does on purpose.
    Failed,
}

/// Something to ask a node for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NewRequest {
    /// The node's number.
    pub node: u32,
    pub kind: RequestKind,
    /// The channel's slot to ask on, 0 if not said. The node has to have that
    /// channel too, and answers on it.
    #[serde(default)]
    pub channel: u32,
    /// For `series`: how far back, in seconds; a day if not said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(example = 86_400))]
    pub seconds: Option<u32>,
    /// For a MeshCore `traceroute`: the repeaters to go through to the node,
    /// in order from the radio out, instead of the path the radio keeps;
    /// none, straight to it. Back the same way. With node 0, to a node known
    /// by its hash alone: the route's last hop, which it then needs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<NodeRoute>,
}

pub type RequestId = i64;

/// How long a request is waited for before it is given up on, in seconds: a
/// minute, longer than the official apps wait, as asking again sooner tends
/// to flood the mesh.
pub const REQUEST_TIMEOUT: i64 = 60;

/// Something a node was asked for, and what it answered.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Request {
    pub id: RequestId,
    pub node: u32,
    pub kind: RequestKind,
    pub channel: u32,
    pub status: RequestStatus,
    /// Why it failed, as the protobufs name it, or `TIMEOUT`.
    pub error: Option<String>,
    /// When it was sent, in seconds since the epoch.
    pub at: i64,
    pub answered_at: Option<i64>,
    /// The packet that answered it, as heard.
    pub answer: Option<Packet>,
    /// What it answered, for a node that answers with no packet, as
    /// MeshCore nodes do.
    #[serde(default)]
    pub reply: Option<RequestReply>,
    /// Sent by the node of its own accord, not asked for: a MeshCore
    /// repeater's or sensor's telemetry, followed with a
    /// [`TelemetryWatch`]. Sent and answered at once.
    #[serde(default)]
    pub pushed: bool,
    /// While it waits: when it is given up on, in seconds since the epoch.
    /// A MeshCore radio says how long its answer should take, and twice that
    /// is waited for; anything else, [`REQUEST_TIMEOUT`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<i64>,
}

/// What a node answered a request with, by what it was asked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RequestReply {
    Regions {
        /// The regions it repeats floods scoped to, by their names, without
        /// `#`.
        #[cfg_attr(feature = "openapi", schema(example = json!(["europe", "galicia"])))]
        regions: Vec<String>,
        /// Whether it repeats floods scoped to no region.
        unscoped: bool,
        /// Its clock as it answered, in seconds since the epoch.
        clock: Option<i64>,
    },
    /// How a MeshCore repeater or room is doing.
    Status(NodeStatus),
    /// What a MeshCore node's sensors read: its own, on channel 1, and to
    /// its admin those of the rest.
    Telemetry { readings: Vec<SensorReading> },
    /// The nodes a MeshCore node hears straight: how many in all, and those
    /// it told, the strongest first.
    Neighbors {
        total: u32,
        nodes: Vec<HeardNeighbor>,
    },
    /// Who runs a MeshCore node, as it says.
    Owner {
        #[cfg_attr(feature = "openapi", schema(example = "v1.18.0"))]
        firmware: String,
        name: String,
        /// What its owner wrote of themselves; empty for nothing.
        owner: String,
    },
    /// Who may log in to a MeshCore node, and as what, as its admin is told.
    AccessList { nodes: Vec<ListedAccess> },
    /// A MeshCore node pinged: how long there and back, and how each end
    /// heard the other.
    Ping {
        round_trip_ms: u32,
        /// The SNR it heard the radio at, in dB.
        snr_there: f32,
        /// The SNR the radio heard it back at, in dB.
        snr_back: f32,
    },
    /// The route to a node and back, each from its first node to its last:
    /// from the radio to the node traced, and from it back to the radio.
    Traceroute { towards: Vec<Hop>, back: Vec<Hop> },
    /// What a MeshCore sensor kept of its readings over the `seconds` asked:
    /// the lowest, the highest and the mean of each; and its clock as it
    /// answered, in seconds since the epoch.
    Series {
        seconds: u32,
        clock: Option<i64>,
        readings: Vec<SeriesReading>,
    },
    /// The way to a MeshCore node and back, as a path discovery found them:
    /// each hop by its hash, with the nodes it may be and the one it most
    /// likely is; there from the radio's side, back from the node's.
    Route {
        there: Vec<RouteHop>,
        back: Vec<RouteHop>,
    },
}

/// How a MeshCore repeater or room says it is doing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NodeStatus {
    /// Its battery, in volts.
    pub voltage: f32,
    /// Packets waiting to go out.
    pub queue: u32,
    /// The noise it hears, in dBm.
    pub noise_floor: i32,
    /// The signal of the last packet it heard, in dBm and dB.
    pub last_rssi: i32,
    pub last_snr: f32,
    pub received: u32,
    pub sent: u32,
    pub received_flood: u32,
    pub received_direct: u32,
    pub sent_flood: u32,
    pub sent_direct: u32,
    pub flood_duplicates: u32,
    pub direct_duplicates: u32,
    /// Seconds it spent sending, and since it started.
    pub airtime: u32,
    pub uptime: u32,
    /// Its error flags; 0 for none.
    pub errors: u32,
    /// A repeater's: seconds it spent receiving, and packets it could not
    /// read.
    pub receive_airtime: Option<u32>,
    pub receive_errors: Option<u32>,
    /// A room's: posts it took, and pushed to those logged in.
    pub posted: Option<u32>,
    pub pushed: Option<u32>,
}

/// What a sensor of a node reads, as Cayenne LPP gives it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SensorReading {
    /// 1 the node's own; the rest, its sensors.
    pub channel: u32,
    /// What it reads, by Cayenne LPP's type: `voltage` (V), `temperature`
    /// (°C), `humidity` (%), `pressure` (hPa), `current` (A), `power` (W),
    /// `illuminance` (lux), `altitude` (m), `percentage`, `energy` (kWh),
    /// `distance` (m), `place` (latitude, longitude, altitude), and others
    /// by their LPP number.
    #[cfg_attr(feature = "openapi", schema(example = "voltage"))]
    pub kind: String,
    /// One value, or three for a place, an acceleration, a rotation or a
    /// colour.
    pub values: Vec<f64>,
}

/// What a sensor kept of one of its readings over a time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SeriesReading {
    /// 1 the node's own; the rest, its sensors.
    pub channel: u32,
    /// What it reads, as a [`SensorReading`]'s kind.
    #[cfg_attr(feature = "openapi", schema(example = "voltage"))]
    pub kind: String,
    pub min: f64,
    pub max: f64,
    pub mean: f64,
}

/// A node another hears straight.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct HeardNeighbor {
    /// The node its key starts with, known or not.
    pub node: u32,
    /// How long ago it last heard it, in seconds.
    pub seconds_ago: u32,
    /// In dB.
    pub snr: f32,
}

/// Who the radio says it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct OwnerSettings {
    /// Up to 39 bytes.
    #[cfg_attr(feature = "openapi", schema(example = "Faro de Hércules"))]
    pub long_name: String,
    /// Up to 4 bytes: four letters, or one emoji.
    #[cfg_attr(feature = "openapi", schema(example = "FARO"))]
    pub short_name: String,
    /// Whether the owner is a licensed radio amateur: the radio may then go
    /// past its region's power and band, and sends nothing encrypted, as
    /// their licence has it. Left out, it stays as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub licensed: Option<bool>,
    /// Whether it tells others nobody reads messages sent to it, as for a
    /// node of the mesh's own. Left out, it stays as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unmessagable: Option<bool>,
    /// A word on how it is, up to 79 bytes, which the radio sends now and
    /// then; empty for none. Only from firmware 2.7.20, which shows it; left
    /// out, it stays as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
}

/// The most bytes a status message takes.
pub const STATUS_MAX: usize = 79;

/// What the radio does in the mesh.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct DeviceSettings {
    /// One of `choices.roles`.
    #[cfg_attr(feature = "openapi", schema(example = "CLIENT"))]
    pub role: String,
}

/// How the radio transmits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LoraSettings {
    /// One of `choices.regions`.
    #[cfg_attr(feature = "openapi", schema(example = "EU_868"))]
    pub region: String,
    /// Whether it uses `modem_preset`, or the bandwidth, spreading factor and
    /// coding rate set by hand.
    pub use_preset: bool,
    /// One of `choices.presets_by_region`'s for its region.
    #[cfg_attr(feature = "openapi", schema(example = "LONG_FAST"))]
    pub modem_preset: String,
    /// Without a preset: one of `choices.bandwidths` (or
    /// `choices.wide_bandwidths` on 2.4 GHz), as the radio keeps it: kHz, but
    /// for a few codes that stand for a fraction (8 is 7.8, 10 is 10.4, 16 is
    /// 15.6, 21 is 20.8, 31 is 31.25, 42 is 41.7, 62 is 62.5, 200 is 203.125,
    /// 400 is 406.25, 800 is 812.5, 1600 is 1625). Left as it is with one.
    #[serde(default)]
    pub bandwidth: u32,
    /// Without a preset: 5 to 12.
    #[serde(default)]
    pub spread_factor: u32,
    /// Without a preset: the n of 4/n, 5 to 8.
    #[serde(default)]
    pub coding_rate: u32,
    /// How many times a packet it sends may be relayed: 1 to 7.
    pub hop_limit: u32,
    /// Whether it transmits at all.
    pub tx_enabled: bool,
    /// What few need to touch. Left out, it stays as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub advanced: Option<LoraAdvanced>,
}

/// How the radio transmits, beyond what most need.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LoraAdvanced {
    /// In dBm, 0 for the most its region allows, which is at most that
    /// (`choices.region_limits`), unless the owner is licensed. The radio
    /// says back what it uses.
    pub tx_power: i32,
    /// Which of its region's frequency slots, from 1; 0 for the one the
    /// primary channel's name picks. As many as its region and bandwidth
    /// make room for.
    pub frequency_slot: u32,
    /// A frequency of its own, in MHz, over the slot: 0 for none. Within its
    /// region's band, unless the owner is licensed.
    pub override_frequency: f32,
    /// Added to the frequency, in MHz, to make up for an off crystal: up to
    /// ±1.
    pub frequency_offset: f32,
    /// Whether it transmits past its region's duty cycle: only where the law
    /// lets it.
    pub override_duty_cycle: bool,
    /// Whether an SX126x chip receives with more gain, for more power.
    pub rx_boosted_gain: bool,
    /// Whether it lets others' gateways put what it sends on MQTT.
    pub ok_to_mqtt: bool,
    /// Whether it leaves aside what reaches it through MQTT.
    pub ignore_mqtt: bool,
    /// Whether its amplifier's fan, on boards with one, is off.
    pub pa_fan_disabled: bool,
}

/// What a region allows, as the firmware has it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct RegionLimits {
    /// Its band, in MHz.
    pub frequency_start: f64,
    pub frequency_end: f64,
    /// The share of the time it may transmit, in %: 100 for no limit.
    pub duty_cycle: f64,
    /// The most power it may transmit with, in dBm.
    pub power_limit: u32,
    /// How its frequency slots are laid out, in MHz: between them, and at
    /// each side of one. Each takes these and its bandwidth; it has as many
    /// as fit, rounded.
    pub spacing: f64,
    pub padding: f64,
    /// The slot it uses when none is set, from 1; 0 when the primary
    /// channel's name picks it: the djb2 hash of that name (its preset's, if
    /// unnamed), modulo how many slots there are, plus one.
    pub default_slot: u32,
}

/// What a channel's key is. The key itself never leaves the daemon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum ChannelKey {
    /// No encryption.
    None,
    /// The well known default key, which everyone has.
    Default,
    /// One of the well known variants of the default key.
    Simple,
    /// A key of its own, 128 bits.
    Aes128,
    /// A key of its own, 256 bits.
    Aes256,
}

/// One of the radio's channels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ChannelSettings {
    /// Its slot, 0 to 7; 0 is the primary.
    pub index: u32,
    /// `PRIMARY`, `SECONDARY` or `DISABLED`.
    pub role: String,
    /// Up to 11 bytes. Empty for a primary channel that takes the modem
    /// preset's name.
    pub name: String,
    pub key: ChannelKey,
    /// Whether what it hears goes up to MQTT.
    pub uplink: bool,
    /// Whether what MQTT has comes down to it.
    pub downlink: bool,
    /// How precisely the radio sends its position on it, in bits of each
    /// coordinate: 0 not at all, 32 exactly, fewer for a place only roughly
    /// where it is; the apps offer 10 (some 23 km off) to 19 (some 46 m). On
    /// a public channel, at most [`PUBLIC_POSITION_PRECISION`].
    #[serde(default)]
    pub position_precision: u32,
    /// Whether anyone can read it: no key, the default one or a simple one,
    /// or, for a secondary without a key of its own, a public primary's.
    #[serde(default)]
    pub public: bool,
    /// Whether what comes on it is to be told of quietly, as for a busy
    /// public channel one keeps all the same.
    #[serde(default)]
    pub muted: bool,
}

/// The most bits of precision the radio sends its position with on a public
/// channel, from firmware 2.8: some 730 m off. It cuts more down to this.
pub const PUBLIC_POSITION_PRECISION: u32 = 15;

/// The codes each setting with a fixed set of values takes, as the
/// protobufs this daemon was built with name them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SettingsChoices {
    pub roles: Vec<String>,
    pub regions: Vec<String>,
    pub presets: Vec<String>,
    /// The presets each region takes, its default first: no other is used.
    pub presets_by_region: std::collections::BTreeMap<String, Vec<String>>,
    /// What each preset stands for, below 1 GHz: to start from when going
    /// without one.
    pub preset_params: std::collections::BTreeMap<String, LoraParams>,
    /// The bandwidths that can be set by hand, as [`LoraSettings::bandwidth`]
    /// takes them; and on 2.4 GHz (`LORA_24`).
    pub bandwidths: Vec<u32>,
    pub wide_bandwidths: Vec<u32>,
    /// What each region allows.
    pub region_limits: std::collections::BTreeMap<String, RegionLimits>,
}

/// How a radio transmits without a preset, or what a preset stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LoraParams {
    pub bandwidth: u32,
    pub spread_factor: u32,
    pub coding_rate: u32,
}

/// The radio's own settings, as it last sent them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NodeSettings {
    pub owner: OwnerSettings,
    pub device: DeviceSettings,
    pub lora: LoraSettings,
    /// All eight slots, in order.
    pub channels: Vec<ChannelSettings>,
    pub choices: SettingsChoices,
    /// The parts of them meshctl has, by their ids (`owner`, `config.device`,
    /// `config.lora`, `channel.0` to `channel.7`): all of the radio's own,
    /// those asked of another node so far. Each other part is as it is by
    /// default, not as the node has it.
    #[serde(default)]
    pub read: Vec<String>,
}

/// What to do with a channel's key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum KeyChange {
    /// Leave it as it is.
    #[default]
    Keep,
    /// No encryption.
    None,
    /// The well known default key.
    Default,
    /// A new random key of 128 bits.
    NewAes128,
    /// A new random key of 256 bits.
    NewAes256,
    /// One's own, given in `custom_key`.
    Custom,
}

/// A channel as it is to be.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ChannelChange {
    pub index: u32,
    pub role: String,
    pub name: String,
    #[serde(default)]
    pub key: KeyChange,
    /// With `key` at `custom`: the key, in base64 as the apps show it, of 16
    /// or 32 bytes (AES-128 or AES-256), or of 1 for one of the simple ones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(example = "1PG7OiApB1nwvP+rz05pAQ=="))]
    pub custom_key: Option<String>,
    pub uplink: bool,
    pub downlink: bool,
    /// As [`ChannelSettings::position_precision`]: 0 to 32, and at most
    /// [`PUBLIC_POSITION_PRECISION`] on a public channel. Left out, it stays
    /// as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position_precision: Option<u32>,
    /// As [`ChannelSettings::muted`]. Left out, it stays as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub muted: Option<bool>,
}

/// The order of a radio's channels: every slot it has a channel in, each
/// once, in the order they are to be. The first becomes the primary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ChannelOrder {
    #[cfg_attr(feature = "openapi", schema(example = json!([0, 2, 1])))]
    pub order: Vec<u32>,
}

/// What becomes of the messages of a channel taken off its radio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum ChannelHistory {
    /// Kept aside, in no conversation: given back if the very same channel
    /// comes back, name and key.
    #[default]
    Keep,
    /// Gone with it.
    Forget,
}

/// A secret of a section of the radio's settings, as a Wi-Fi password, asked
/// for on its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SectionSecret {
    #[cfg_attr(feature = "openapi", schema(example = "config.network"))]
    pub section: String,
    #[cfg_attr(feature = "openapi", schema(example = "wifi_psk"))]
    pub field: String,
    pub value: String,
}

/// A channel's key itself, asked for on its own: the one secret of the radio
/// meshctl hands out, and only when asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ChannelSecret {
    /// Its slot, 0 to 7.
    pub index: u32,
    pub kind: ChannelKey,
    /// In base64, as the apps show it; empty when it has none.
    #[cfg_attr(feature = "openapi", schema(example = "1PG7OiApB1nwvP+rz05pAQ=="))]
    pub key: String,
}

/// What a node administered over the mesh is told to do with another node of
/// its own list, which it does not let be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum NodeDbAction {
    /// Keep it as a contact, key and all, and as a favourite.
    Contact,
    /// No longer a favourite.
    Unfavorite,
    /// Ignore it: drop what it sends. Kept so even if it never heard it.
    Ignore,
    /// No longer ignore it.
    Unignore,
    /// Forget it, until heard again.
    Remove,
}

/// A change to a node's own list of nodes: of a node the radio knows, by its
/// number, or, to send as a contact, one shared as a link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NodeDbChange {
    pub action: NodeDbAction,
    /// The node, by its number, among those the radio knows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<u32>,
    /// A contact's link, as the apps share them, in place of `node`: only
    /// to send as a contact.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(example = "https://meshtastic.org/v/#..."))]
    pub link: Option<String>,
}

/// A node's status message, asked of it apart from the rest of its
/// settings: none if its firmware has none, or it did not say.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NodeStatusMessage {
    #[cfg_attr(feature = "openapi", schema(example = "En casa"))]
    pub status: Option<String>,
}

/// What to change of the radio's settings: each part given is set whole,
/// each part left out stays as it is.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NodeSettingsChange {
    #[serde(default)]
    pub owner: Option<OwnerSettings>,
    #[serde(default)]
    pub device: Option<DeviceSettings>,
    #[serde(default)]
    pub lora: Option<LoraSettings>,
    /// Only the channels to change.
    #[serde(default)]
    pub channels: Vec<ChannelChange>,
}

/// What a setting holds, and so how it is shown and what it takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum FieldKind {
    /// `true` or `false`.
    Bool,
    /// A whole number, within `min` and `max` when given.
    Integer,
    /// A number, within `min` and `max` when given.
    Number,
    Text,
    /// One of `choices`, by its code.
    Choice,
    /// Any of `choices`, each a flag the radio keeps as a bit: as a list of
    /// their codes.
    Flags,
}

/// One setting of a section, as the protobufs describe it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SettingsField {
    /// Its path in the section, with dots into what it nests.
    #[cfg_attr(feature = "openapi", schema(example = "position_broadcast_secs"))]
    pub name: String,
    /// What the protobufs call it, in English.
    #[cfg_attr(feature = "openapi", schema(example = "Broadcast Interval"))]
    pub label: Option<String>,
    /// What the protobufs say of it, in English.
    pub description: Option<String>,
    #[cfg_attr(feature = "openapi", schema(example = "seconds"))]
    pub unit: Option<String>,
    pub kind: FieldKind,
    pub min: Option<f64>,
    pub max: Option<f64>,
    /// For a choice, the codes it takes.
    pub choices: Vec<String>,
    /// A password or a key: never shown, only whether it is set, and only
    /// ever written.
    pub secret: bool,
    /// Whether it is only for radios built by hand.
    pub diy_only: bool,
    /// What it is now; none for a secret.
    #[cfg_attr(feature = "openapi", schema(value_type = Object))]
    pub value: Option<serde_json::Value>,
    /// Whether it holds something: for a secret, whether one is set.
    pub set: bool,
    /// A secret that is never read back, only written: a MeshCore node's
    /// admin password, which its console never says.
    #[serde(default)]
    pub write_only: bool,
}

/// A part of the radio's configuration, or of one of its modules.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SettingsSection {
    /// `config.` or `module.` and its name in the protobufs.
    #[cfg_attr(feature = "openapi", schema(example = "module.telemetry"))]
    pub id: String,
    /// Its name in the protobufs.
    #[cfg_attr(feature = "openapi", schema(example = "telemetry"))]
    pub name: String,
    /// Whether it is a module rather than the radio's own configuration.
    pub module: bool,
    pub fields: Vec<SettingsField>,
}

/// What putting a copy of a radio back on it would change, read before it
/// does.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct BackupPreview {
    pub kind: RadioKind,
    /// When the copy was made, if it says: one of a MeshCore radio does; a
    /// Meshtastic `.cfg`, as its apps make it, does not.
    pub made_at: Option<i64>,
    /// The name of the node it is a copy of.
    pub name: Option<String>,
    pub identity: BackupIdentity,
    /// Every setting it changes, those of a Meshtastic radio's sections by
    /// their names in the protobufs, `owner` first; those of a MeshCore
    /// radio, in section `meshcore`, by their names in its settings.
    pub settings: Vec<SettingDifference>,
    /// Every channel's slot it changes.
    pub channels: Vec<ChannelDifference>,
    /// On MeshCore, the favourite contacts it holds, each added as it was,
    /// or written over if the radio has it.
    pub favorites: u32,
}

/// The copies meshctl keeps of a radio's own settings, in its data
/// directory, and how often it makes one on its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Backups {
    pub schedule: BackupSchedule,
    /// The newest first.
    pub kept: Vec<KeptBackup>,
}

/// How often meshctl makes a copy of a radio's own settings on its own,
/// while the radio is connected, and how many of those it keeps: the
/// oldest let go past them. Those made when asked are kept until removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct BackupSchedule {
    pub every: BackupEvery,
    /// 1 to 100, as chosen; none for as many as `every` keeps by default
    /// (14 daily, 5 weekly), following it when it changes.
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(example = 14))]
    pub keep: Option<u32>,
}

impl BackupSchedule {
    /// How many are kept: as chosen, or as `every` keeps by default.
    pub fn kept(&self) -> u32 {
        self.keep.unwrap_or(self.every.kept_by_default())
    }
}

/// How often a copy is made on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum BackupEvery {
    Never,
    Daily,
    Weekly,
}

impl BackupEvery {
    /// How many copies are kept unless said otherwise: two weeks of daily
    /// ones, a month of weekly ones.
    pub fn kept_by_default(self) -> u32 {
        match self {
            Self::Never | Self::Daily => 14,
            Self::Weekly => 5,
        }
    }
}

/// A copy kept of a radio's own settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct KeptBackup {
    /// Its file's name, which names it in the API.
    #[cfg_attr(
        feature = "openapi",
        schema(example = "meshctl-Casa-20261206-125523.cfg")
    )]
    pub name: String,
    /// When it was made, in seconds since 1970.
    pub made_at: i64,
    /// In bytes.
    pub size: u64,
    /// Made on its own, as scheduled, and let go as newer ones are; else
    /// made when asked, and kept until removed.
    pub scheduled: bool,
}

/// Whose node a radio is after a copy is put back: its identity, its
/// private key, and on MeshCore the node number made from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum BackupIdentity {
    /// The copy is of this very node.
    Same,
    /// The copy is of another node, or of this one before it was keyed
    /// anew: put back with its identity, the radio is that node, and those
    /// who knew it as it is now no longer reach it until it advertises.
    Other,
    /// The copy holds no private key, as a MeshCore radio built without
    /// letting it out makes: the radio stays who it is.
    Absent,
}

/// A setting a copy changes: what it is now, and in the copy.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SettingDifference {
    /// Its section's id, as in the sections' settings, `owner` for the
    /// radio's names, or `meshcore`.
    #[cfg_attr(feature = "openapi", schema(example = "config.lora"))]
    pub section: String,
    /// Its path in the section, with dots into what it nests.
    #[cfg_attr(feature = "openapi", schema(example = "region"))]
    pub field: String,
    /// What the protobufs call it, in English, if they do.
    pub label: Option<String>,
    pub kind: FieldKind,
    /// A password or a key: neither value said, only that it changes.
    pub secret: bool,
    #[cfg_attr(feature = "openapi", schema(value_type = Object))]
    pub now: Option<serde_json::Value>,
    #[cfg_attr(feature = "openapi", schema(value_type = Object))]
    pub then: Option<serde_json::Value>,
}

/// A channel's slot a copy changes: its name now and in the copy, none for
/// an empty slot, and whether its key changes. Keys are never said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ChannelDifference {
    pub slot: u32,
    pub now: Option<String>,
    pub then: Option<String>,
    pub key: bool,
}

/// New values for some settings of a section, by their names. What is not
/// given stays as it is.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SectionChange {
    #[cfg_attr(feature = "openapi", schema(value_type = Object, example = json!({"device_update_interval": 1800})))]
    #[serde(default)]
    pub values: std::collections::BTreeMap<String, serde_json::Value>,
    /// Only for `config.position`, with `fixed_position` on, as it is or as
    /// set along: where the radio is, which it says instead of what its GPS
    /// reads. Without it, a position fixed keeps the one it has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fixed_position: Option<FixedPosition>,
}

/// Where a radio is, as set by hand.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct FixedPosition {
    /// Degrees north, from -90 to 90.
    #[cfg_attr(feature = "openapi", schema(example = 43.3623))]
    pub latitude: f64,
    /// Degrees east, from -180 to 180.
    #[cfg_attr(feature = "openapi", schema(example = -8.4115))]
    pub longitude: f64,
    /// Metres above sea level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(example = 54))]
    pub altitude: Option<i32>,
}

/// What a change of settings set off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SettingsApplied {
    /// Whether the radio reboots to apply them, and so drops its link for a
    /// moment.
    pub reboots: bool,
}

/// What a node can be told to do, as its admin: the radio
/// itself, or another node over the mesh.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum NodeAction {
    /// Reboot, in a few seconds.
    Reboot,
    /// Shut down, in a few seconds, until someone switches it on.
    Shutdown,
    /// Forget the nodes it knows, but its favourites.
    ForgetNodes,
    /// Take the factory's configuration again: names, LoRa, channels and
    /// admin keys among it; its Bluetooth pairings are kept.
    FactoryReset,
    /// Of a MeshCore repeater, room or sensor: say who it is to the whole
    /// mesh.
    Advert,
    /// Of a MeshCore repeater, room or sensor: say who it is to those that
    /// hear it directly.
    AdvertZeroHop,
    /// Of a MeshCore repeater, room or sensor: set its clock to the radio's,
    /// if behind it; never back. Of the radio itself: set its clock to
    /// meshctl's host's; a MeshCore radio's only forward, refused if it is
    /// ahead (`radio_refused`), and none by a host's that reads before 19
    /// December 2026.
    SyncClock,
    /// Of a MeshCore repeater: ask the repeaters that hear it to say so,
    /// which its neighbours then show.
    DiscoverNeighbors,
    /// Of a MeshCore repeater, room or sensor: set its counters back to
    /// zero.
    ClearStats,
}

/// An action for a node to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ActionRequest {
    pub action: NodeAction,
}

/// The public keys a Meshtastic radio takes admin requests from, over the
/// mesh, sealed to it: up to three, each in base64 as the apps show it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct AdminKeys {
    #[cfg_attr(
        feature = "openapi",
        schema(example = json!(["DewQBQ3sEAUN7BAFDewQBQ3sEAUN7BAFDewQBQ3sEAU="]))
    )]
    pub keys: Vec<String>,
    /// Whether the radio is managed: changed only by those keys, not by
    /// its own apps. meshctl does not change it; it takes at least one key.
    #[serde(default)]
    pub managed: bool,
}

/// One radio's hearing of a packet, in the order they are kept.
pub type SightingId = i64;

/// A packet a radio heard, whatever it carries: what the radio sees of the
/// mesh, as it sees it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Packet {
    /// This hearing of it, by which pages of them are read.
    pub id: SightingId,
    /// Its id on the mesh, which with `from` names it.
    pub packet_id: u32,
    pub from: u32,
    /// 4294967295 for everyone.
    pub to: u32,
    /// The channel's slot on the radio.
    pub channel: u32,
    /// What it carries, as the protobufs name it, or its number when they
    /// do not know it; none while it is encrypted.
    #[cfg_attr(feature = "openapi", schema(example = "TEXT_MESSAGE_APP"))]
    pub port: Option<String>,
    /// What it carries, read: a text as a string, a protobuf as its JSON. None
    /// when it cannot be read, or is kept back, as the radios' administration.
    #[cfg_attr(feature = "openapi", schema(value_type = Object))]
    pub payload: Option<serde_json::Value>,
    pub request_id: Option<u32>,
    pub reply_id: Option<u32>,
    pub want_response: bool,
    /// Encrypted to the radio's own key, not a channel's.
    pub pki: bool,
    /// When it was received, in seconds since the epoch.
    pub at: i64,
    pub snr: Option<f32>,
    pub rssi: Option<i32>,
    /// How many hops it took, when it says.
    pub hops_away: Option<u32>,
    pub hop_limit: u32,
    pub hop_start: u32,
    /// The last byte of the node that relayed it last.
    pub relay_node: Option<u32>,
    pub via_mqtt: bool,
}

/// What kind of thing a packet carries, as the live view sorts them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum PacketKind {
    Text,
    Position,
    NodeInfo,
    Routing,
    Telemetry,
    Traceroute,
    Neighbors,
    /// Still encrypted: no port known.
    Encrypted,
    /// Any other port.
    Other,
}

impl PacketKind {
    pub const ALL: [Self; 9] = [
        Self::Text,
        Self::Position,
        Self::NodeInfo,
        Self::Routing,
        Self::Telemetry,
        Self::Traceroute,
        Self::Neighbors,
        Self::Encrypted,
        Self::Other,
    ];

    /// The ports of it, as the protobufs name them, and the kinds of payload
    /// of MeshCore's, as its firmware names them: what is sealed between two
    /// nodes is encrypted; the others go by what they are not.
    pub fn ports(self) -> &'static [&'static str] {
        match self {
            Self::Text => &["TEXT_MESSAGE_APP", "TEXT_MESSAGE_COMPRESSED_APP", "GRP_TXT"],
            Self::Position => &["POSITION_APP"],
            Self::NodeInfo => &["NODEINFO_APP", "ADVERT"],
            Self::Routing => &["ROUTING_APP", "ACK", "PATH"],
            Self::Telemetry => &["TELEMETRY_APP"],
            Self::Traceroute => &["TRACEROUTE_APP", "TRACE"],
            Self::Neighbors => &["NEIGHBORINFO_APP"],
            Self::Encrypted => &["TXT_MSG", "REQ", "RESPONSE", "ANON_REQ", "GRP_DATA"],
            Self::Other => &[],
        }
    }

    /// The kind of a packet by its port, none while it is encrypted.
    pub fn of(port: Option<&str>) -> Self {
        let Some(port) = port else {
            return Self::Encrypted;
        };
        Self::ALL
            .into_iter()
            .find(|kind| kind.ports().contains(&port))
            .unwrap_or(Self::Other)
    }
}

/// How a packet reached the radio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum PacketReach {
    /// Straight from its sender, no hops.
    Direct,
    /// Through other nodes, hop by hop.
    Mesh,
    Mqtt,
}

/// Which packets the live view shows: all of them with nothing set.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PacketFilter {
    pub kind: Option<PacketKind>,
    /// The channel's slot.
    pub channel: Option<u32>,
    pub reach: Option<PacketReach>,
    /// Only those from or to this node.
    pub node: Option<u32>,
    /// None from this node: the radio's own, to leave them out.
    pub not_from: Option<u32>,
}

impl PacketFilter {
    /// Whether a packet is one of those it lets through.
    pub fn lets(&self, packet: &Packet) -> bool {
        self.kind
            .is_none_or(|kind| PacketKind::of(packet.port.as_deref()) == kind)
            && self.channel.is_none_or(|channel| packet.channel == channel)
            && self.reach.is_none_or(|reach| match reach {
                PacketReach::Direct => packet.hops_away == Some(0),
                PacketReach::Mesh => packet.hops_away.is_some_and(|hops| hops > 0),
                PacketReach::Mqtt => packet.via_mqtt,
            })
            && self
                .node
                .is_none_or(|node| packet.from == node || packet.to == node)
            && self.not_from.is_none_or(|num| packet.from != num)
    }
}

/// How the interface looks and speaks, the same in every browser that opens
/// it: kept by the daemon, not by each browser.
///
/// Whatever is missing when it is written takes its default, so a client that
/// does not know of a newer preference leaves it as it was meant to be.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(default)]
pub struct Preferences {
    pub theme: Theme,
    pub accent: Accent,
    /// How the maps are drawn: OpenStreetMap's tiles, or vector maps.
    pub map_engine: MapEngine,
    /// The maps' own theme, which may differ from the rest.
    pub map_theme: MapTheme,
    /// The maps' colours: OpenStreetMap's, or none but greys, for the nodes
    /// and routes on them to stand out.
    pub map_colors: MapColors,
    /// Whether the map's legend is folded away, for more map.
    pub map_legend_folded: bool,
    /// Which of the map's legend entries are switched off on Meshtastic, their
    /// nodes away from it, a bit each: heard directly 1, one or two hops 2,
    /// three or four 4, further 8, routers 16, base stations 32.
    pub map_hidden_meshtastic: u8,
    /// The same on MeshCore: companions 1, repeaters 2, rooms 4, sensors 8,
    /// those heard directly 16.
    pub map_hidden_meshcore: u8,
    /// The interface's language; none for the browser's.
    pub language: Option<Language>,
    /// How the nodes list is sorted; none for favourites first, then the
    /// most recently heard.
    pub nodes_sort: Option<NodesSort>,
    /// Which nodes the nodes list shows on Meshtastic.
    pub nodes_filter_meshtastic: NodesFilter,
    /// Which nodes the nodes list shows on MeshCore.
    pub nodes_filter_meshcore: NodesFilter,
    /// Over how long a node's telemetry is charted, in seconds; none for a
    /// day.
    pub telemetry_window: Option<u32>,
    /// Which groups of a node's telemetry charts are folded away, a bit each:
    /// device 1, signal 2, environment 4, power 8.
    pub telemetry_folded: u8,
    /// Whether the live view shows what the radio itself sends too: by
    /// default it leaves it out.
    pub packets_with_own: bool,
    /// Which of the conversations' sections are folded away, in the sidebar
    /// and on a phone, a bit each: channels 1, rooms 2, direct 4.
    pub sections_folded: u8,
    /// Whether web addresses in messages show nothing of their page: by
    /// default they show a preview of it, which the daemon asks their site
    /// for.
    pub no_link_previews: bool,
    /// Whether the coverages on the map leave out a mark where each antenna
    /// is: by default they show it.
    pub coverage_sites_hidden: bool,
    /// Whether the nodes are away from the map while a coverage is shown on
    /// it, for the coverages alone: by default they stay.
    pub coverage_nodes_hidden: bool,
}

/// Which nodes the nodes list shows, on one mesh: by default all of them
/// but those ignored, which are away from the map too.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(default)]
pub struct NodesFilter {
    /// Only those reached so; none for all.
    pub reach: Option<NodesReach>,
    /// Only those heard so many seconds ago at most; none for all.
    pub active: Option<u32>,
    /// Which are away, a bit each. Their kinds: on Meshtastic clients, base
    /// stations too, 1, routers 2, trackers and sensors 8; on MeshCore
    /// companions 1, repeaters 2, rooms 4, sensors 8. Then those only
    /// meshctl keeps, not added on MeshCore, 16; those with no name, whose
    /// node info never came, 32.
    pub hidden: u8,
    /// Whether those ignored are shown too.
    pub ignored: bool,
}

/// How the nodes shown by the nodes list are reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum NodesReach {
    /// Heard straight from them.
    Direct,
    /// Through other nodes: on MeshCore, by a route through repeaters.
    Mesh,
    Mqtt,
    /// With no route kept to them, on MeshCore: what is sent floods.
    Unrouted,
}

/// A column of the nodes list to sort by, and which way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NodesSort {
    pub column: NodesColumn,
    /// The other way from its most useful one: names from Z, the least
    /// recently heard first, the farthest first, the emptiest battery first.
    #[serde(default)]
    pub reversed: bool,
}

/// A column the nodes list can be sorted by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum NodesColumn {
    Name,
    Heard,
    Reach,
    Power,
    Hardware,
}

/// Light or dark.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    /// Whichever the system of each browser prefers.
    #[default]
    System,
    Light,
    Dark,
}

/// The colour that marks what is active and what can be done.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Accent {
    #[default]
    Amber,
    Blue,
    Teal,
    Violet,
    Coral,
    /// The interface in one colour.
    Gray,
}

/// The maps' theme.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum MapTheme {
    /// The same as the rest of the interface.
    #[default]
    Page,
    Light,
    Dark,
}

/// How the maps are drawn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum MapEngine {
    /// OpenStreetMap's own tiles, as pictures.
    #[default]
    Png,
    /// Vector maps, sharp at any zoom: OpenFreeMap's styles, made from
    /// OpenStreetMap's data.
    Vector,
}

/// The colours of the maps' tiles.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum MapColors {
    /// OpenStreetMap's own.
    #[default]
    Full,
    /// Greys only, light or dark as the map's theme is.
    Gray,
    /// Vector maps' brightest, OpenStreetMap's own look, made dark for a
    /// dark map; OpenStreetMap's tiles, as in colour.
    Vivid,
}

/// A language the interface speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Language {
    En,
    Es,
    Gl,
    Pt,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_read_as_people_write_them() {
        assert_eq!(preset_name("LONG_FAST"), "LongFast");
        assert_eq!(preset_name("NARROW_FAST"), "NarrowFast");
        assert_eq!(preset_name("LONG_MODERATE"), "LongMod");
        assert_eq!(unnamed_channel(None), "Custom");
    }

    #[test]
    fn a_map_view_is_an_area_on_the_map() {
        let view = |south, west, north, east| MapView {
            south,
            west,
            north,
            east,
        };
        // A Coruña; across the antimeridian; the whole world.
        for valid in [
            view(43.2, -8.7, 43.5, -8.1),
            view(-20.0, 170.0, -10.0, 190.0),
            view(-90.0, -180.0, 90.0, 180.0),
        ] {
            assert!(valid.is_valid(), "{valid:?}");
        }
        for not in [
            view(43.5, -8.7, 43.2, -8.1),
            view(43.2, -8.1, 43.5, -8.7),
            view(-91.0, -8.7, 43.5, -8.1),
            view(0.0, -200.0, 10.0, 200.0),
            view(0.0, 200.0, 10.0, 210.0),
            view(f64::NAN, -8.7, 43.5, -8.1),
        ] {
            assert!(!not.is_valid(), "{not:?}");
        }
    }

    #[test]
    fn a_badge_says_what_it_shows() {
        let badge = Badge {
            color: Some("#f0a63a".into()),
            content: BadgeContent::Icon {
                icon: BadgeIcon::Meshtastic,
            },
        };
        assert_eq!(
            serde_json::to_string(&badge).unwrap(),
            r##"{"color":"#f0a63a","content":{"kind":"icon","icon":"meshtastic"}}"##
        );
        // A radio added without one: the rail's colour, and its initials.
        let settings: RadioSettings =
            serde_json::from_str(r#"{"name":"Home","kind":"meshtastic","address":"192.168.1.10"}"#)
                .unwrap();
        assert!(settings.shown);
        assert_eq!(settings.badge, Badge::default());
        assert_eq!(settings.badge.content, BadgeContent::Initials);
    }

    #[test]
    fn preferences_fill_in_what_is_missing() {
        // What an older meshctl kept, and this one no longer has, is left out.
        let preferences: Preferences =
            serde_json::from_str(r#"{"theme":"dark","map_routes":true}"#).unwrap();
        assert_eq!(
            preferences,
            Preferences {
                theme: Theme::Dark,
                ..Default::default()
            }
        );
        assert_eq!(
            serde_json::to_string(&Preferences::default()).unwrap(),
            r#"{"theme":"system","accent":"amber","map_engine":"png","map_theme":"page","map_colors":"full","map_legend_folded":false,"map_hidden_meshtastic":0,"map_hidden_meshcore":0,"language":null,"nodes_sort":null,"nodes_filter_meshtastic":{"reach":null,"active":null,"hidden":0,"ignored":false},"nodes_filter_meshcore":{"reach":null,"active":null,"hidden":0,"ignored":false},"telemetry_window":null,"telemetry_folded":0,"packets_with_own":false,"sections_folded":0,"no_link_previews":false,"coverage_sites_hidden":false,"coverage_nodes_hidden":false}"#
        );
    }

    #[test]
    fn errors_travel_as_codes() {
        let body = Error::from(ErrorCode::NotFound);
        assert_eq!(
            serde_json::to_string(&body).unwrap(),
            r#"{"error":"not_found"}"#
        );
        // Which setting, only where there is one.
        let body = Error {
            error: ErrorCode::InvalidSettings,
            setting: Some("tx_power".into()),
        };
        let said = r#"{"error":"invalid_settings","setting":"tx_power"}"#;
        assert_eq!(serde_json::to_string(&body).unwrap(), said);
        assert_eq!(serde_json::from_str::<Error>(said).unwrap(), body);
    }
}
