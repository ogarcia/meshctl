// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The interface's frame, and what keeps it current: the connection to the
//! daemon, the radios, and what the selected one knows.
//!
//! The frame is two bars on the left and the page on the right. The first bar
//! holds the radios, one button each, and meshctl's own settings at its foot.
//! The second holds what there is to see of the selected radio: its pages, its
//! channels and its direct conversations, and the radio itself at its foot.
//! Over the page, a bar says what is showing and what can be done with it.

use crate::badge::{self, Face};
use crate::chat::{ChatView, node_name, peer_of, short_name, title};
use crate::daemon::{self, Events, Failure};
use crate::empty::EmptyState;
use crate::i18n::{I18nContextProvider, Locale, t, t_string, td_string, use_i18n};
use crate::map::MapView;
use crate::mesh::{
    DATABASE, IGNORED, MESSAGE_OFF, MeshView, RADIO_MUTED, STAR, ago, avatar_style, ignored_words,
    model, reach_words,
};
use crate::node::NodeView;
use crate::packets::{KEPT, PacketsView};
use crate::preferences::PreferencesView;
use crate::radios::{Editing, RadiosView};
use crate::settings::SettingsView;
use crate::traces::{Traceroute, TracerouteId, TracerouteStatus};
use gloo_timers::future::sleep;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_i18n::I18nContext;
use meshctl_api::events::ServerMessage;
use meshctl_api::{
    Accent, BatteryShown, Channel, Conversation, LinkState, MapColors, MapEngine, MapTheme,
    Message, NewRequest, Node, NodeCheck, NodeLatest, Pace, Packet, PacketFilter, Peer, Power,
    Preferences, Radio, RadioId, RadioKind, Request, RequestKind, RequestStatus, SightingId,
    Status, Theme,
};
use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

/// How long to wait before trying the daemon again.
const RETRY: Duration = Duration::from_secs(3);

/// How often "heard 5 min ago" is worked out again: often enough for what
/// is awaited to be seen going, five seconds at a time.
const CLOCK_TICK: Duration = Duration::from_secs(5);

/// How long after its time is up a login another client waits for is taken
/// as over, in milliseconds: the daemon's answer to it takes a moment more.
const LOGIN_GRACE_MS: u64 = 3000;

/// How long something sent to a node may take to go before it is said to
/// wait its turn: a radio free sends it in less.
const QUEUED_AFTER: Duration = Duration::from_millis(600);

/// How the connection to the daemon is doing, beyond the radios' own links.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Daemon {
    Connecting,
    Connected,
    Unreachable,
    NeedsToken,
}

/// Where a node's page was opened from, to go back to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Back {
    Page(Page),
    /// Another node's page, as through its neighbours.
    Node(u32),
}

/// A MeshCore route being given by picking its repeaters on the map, from
/// its drawer, which takes it back as it was left and with what was picked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoutePick {
    /// The node whose page the drawer is on, to go back to.
    pub page: u32,
    /// The drawer's own node: a contact's, or none where it is picked in it.
    pub drawer: Option<u32>,
    /// The node the route goes to, or that node by its hash alone.
    pub target: Option<u32>,
    pub end: Option<String>,
    /// How many bytes a hop.
    pub width: u8,
    /// The hops, from the radio out: those it had, and those picked.
    pub hops: Vec<String>,
    /// The node each hop was picked as, on the map, where several share
    /// its hash: none for those it had.
    pub picked: Vec<Option<u32>>,
    /// Those it had, and the nodes they were, for nothing picked.
    pub kept: Vec<String>,
    pub kept_picked: Vec<Option<u32>>,
    /// While on the map; done, back to the drawer.
    pub picking: bool,
}

/// How many steps back are kept: enough for any walk through neighbours.
const BACK_KEPT: usize = 20;

/// How many pages' scrolling is kept: those steps back, and the pages.
const SCROLLS_KEPT: usize = 40;

/// What scrolls the page.
fn scroller() -> Option<web_sys::Element> {
    document().query_selector("main").ok().flatten()
}

/// Which page is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    /// The selected radio's nodes where they are: the front page.
    Map,
    /// The selected radio's nodes.
    Nodes,
    /// What the selected radio hears, as it hears it.
    Packets,
    /// The selected radio's messages, searched.
    Search,
    /// The open conversation.
    Chat,
    /// The open node.
    Node,
    /// The selected radio's own settings.
    RadioSettings,
    /// The open node's settings, as its admin over the mesh: the same as
    /// the radio's own.
    NodeSettings,
    /// meshctl's: how the interface looks.
    Preferences,
    /// meshctl's: the radios it connects to.
    Radios,
    /// meshctl's: what it answers on its own, and where.
    AutoReplies,
    /// meshctl's: what it notifies of.
    Notifications,
    /// meshctl's: how the maps are.
    MapSettings,
    /// meshctl's: what it keeps, and for how long.
    Data,
    /// On a phone: the selected radio's channels and direct conversations,
    /// which a wider screen has aside.
    Chats,
    /// On a phone: the selected radio's channels to edit, from its chats,
    /// with no other of its settings.
    Channels,
    /// On a phone: the rest, that a wider screen has in its bars: the radio's
    /// own node and settings, the radios, the preferences.
    More,
}

impl Page {
    /// Whether it is one of meshctl's own settings, not a radio's.
    fn is_meshctl(self) -> bool {
        matches!(
            self,
            Self::Preferences
                | Self::Radios
                | Self::AutoReplies
                | Self::Notifications
                | Self::MapSettings
                | Self::Data
        )
    }
}

/// A discovery of the nodes a MeshCore radio hears straight: sent, its tag
/// once the daemon says it, and those that answered, as they come.
#[derive(Debug, Clone, PartialEq)]
pub struct Discovery {
    pub radio: RadioId,
    pub tag: Option<u32>,
    /// When it was sent, in seconds since the epoch.
    pub at: u32,
    /// Every answer heard while it was sent, by the tag it came with: one
    /// may come before the tag is known.
    pub found: Vec<(u32, Found)>,
}

/// A node that answered a discovery.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub node: u32,
    pub public_key: String,
    pub role: String,
    pub snr_there: f32,
    pub snr_back: f32,
    pub rssi: i32,
}

/// A line of a node's console: a command sent, or what it answered.
#[derive(Debug, Clone, PartialEq)]
pub struct ConsoleLine {
    pub radio: RadioId,
    pub node: u32,
    /// A command sent, rather than an answer.
    pub mine: bool,
    /// Of a command sent, whether its answer came, which goes after it; of
    /// an answer, whether to a command known.
    pub paired: bool,
    /// An answer: empty, to a command known, for nothing said.
    pub text: String,
    /// In seconds since the epoch.
    pub at: i64,
}

/// A room's login, as the interface knows it.
#[derive(Debug, Clone, PartialEq)]
pub struct RoomState {
    pub node: u32,
    /// As last read or made; none until read.
    pub login: Option<meshctl_api::NodeLogin>,
    /// Whether a login is under way.
    pub busy: bool,
    /// When, by this browser's clock in milliseconds, the login under way
    /// stops being waited for, and for how long in all, once the daemon says.
    pub until: Option<(f64, f64)>,
    /// Why the last login failed.
    pub error: Option<Failure>,
}

/// Everything the interface shows, kept current by [`follow`].
#[derive(Clone, Copy)]
pub struct Live {
    pub daemon: RwSignal<Daemon>,
    pub page: RwSignal<Page>,
    /// Whether the bars are open over the page, on a narrow screen.
    pub menu: RwSignal<bool>,
    pub preferences: RwSignal<Preferences>,
    /// `None` until the daemon has said which radios there are.
    pub radios: RwSignal<Option<Vec<Radio>>>,
    pub selected: RwSignal<Option<RadioId>>,
    /// The selected radio's kind, told only as it changes: not as the radios
    /// are read again, which they are at every message, and would draw
    /// anew whatever goes by it, its menus closed.
    kind: Memo<Option<RadioKind>>,
    /// The radio settings' tab, kept as it was left or as a shortcut asks.
    pub settings_tab: RwSignal<crate::settings::Tab>,
    /// The screen of a node's settings shown, administered over the mesh, by
    /// its id; none for their menu, where they open.
    pub node_screen: RwSignal<Option<String>>,
    /// How far down their menu was scrolled as one of its screens opened, to
    /// come back to it there.
    node_menu_top: StoredValue<i32>,
    /// The MeshCore node the radio is logged in to as its admin, as its
    /// page last read it: by radio and node, the one administered.
    pub node_admin: RwSignal<Option<(RadioId, u32)>>,
    /// The same, for a MeshCore radio, whose tabs are its own.
    pub meshcore_tab: RwSignal<crate::meshcore_settings::MeshcoreTab>,
    /// The section of a MeshCore radio's device tab shown.
    pub meshcore_part: RwSignal<crate::meshcore_settings::DevicePart>,
    /// What the radios' editor is open on.
    pub radio_editing: RwSignal<Editing>,
    /// The automatic replies, in order, once read.
    pub auto_replies: RwSignal<Option<Vec<meshctl_api::AutoReply>>>,
    /// What the automatic replies' editor is open on.
    pub reply_editing: RwSignal<crate::auto_replies::ReplyEditing>,
    /// Of the selected radio.
    pub status: RwSignal<Option<Status>>,
    /// Of the selected radio.
    pub nodes: RwSignal<BTreeMap<u32, Node>>,
    /// The radio whose nodes are all read: until it is the selected one,
    /// what there is of it may be partial.
    pub loaded: RwSignal<Option<RadioId>>,
    /// Of the selected radio.
    pub channels: RwSignal<Vec<Channel>>,
    /// Of the selected radio.
    pub conversations: RwSignal<Vec<Conversation>>,
    /// Whether the open conversation is being read: shown, and down at its
    /// newest. What comes to it then is read as it comes.
    pub reading: RwSignal<bool>,
    /// The emojis picked most, as the daemon counts them: none until the
    /// picker first needs them.
    pub emojis: RwSignal<Option<Vec<String>>>,
    /// The conversation open in the chat, if any.
    pub open: RwSignal<Option<Peer>>,
    /// The messages of the open conversation, oldest first.
    pub thread: RwSignal<Vec<Message>>,
    /// Whether the thread has the conversation's first message: no older
    /// ones to read.
    pub thread_first: RwSignal<bool>,
    /// Whether the thread stops short of the conversation's newest, read
    /// around a message gone to: what comes is not put at its end.
    pub thread_cut: RwSignal<bool>,
    /// The message to bring into view as the thread comes, glowing a moment.
    pub jump: RwSignal<Option<meshctl_api::MessageId>>,
    /// Of the selected radio, the newest first.
    pub traceroutes: RwSignal<Vec<Traceroute>>,
    /// The selected radio's waypoints, those not gone.
    pub waypoints: RwSignal<Vec<meshctl_api::waypoints::Waypoint>>,
    /// A waypoint being shared, where, or changed, which: its form open.
    pub waypoint_form: RwSignal<Option<crate::waypoints::Form>>,
    /// What the selected radio heard, the newest first.
    pub packets: RwSignal<Vec<Packet>>,
    /// Which packets the live view shows, but for the radio's own: those go
    /// by the preferences, as its node changes with the radio.
    pub packet_filter: RwSignal<PacketFilter>,
    /// Packets come while the live view holds still, the newest first: to
    /// go on top of it once it goes on.
    pub packets_held: RwSignal<Vec<Packet>>,
    /// Whether the live view was paused.
    pub packets_paused: RwSignal<bool>,
    /// Whether the live view is scrolled away from its top, being read.
    pub packets_away: RwSignal<bool>,
    /// Whether there is nothing older than what the live view has.
    pub packets_end: RwSignal<bool>,
    /// The newest packet when the live view was last read or opened: those
    /// after it are new, and show it as they come.
    pub packets_mark: RwSignal<SightingId>,
    /// The node whose page is open, if any.
    pub node: RwSignal<Option<u32>>,
    /// Where the open node's page was opened from, the latest last.
    pub back: RwSignal<Vec<Back>>,
    /// How far down each page left was scrolled, the latest last: to come
    /// back to it there, and to open any other at its top.
    scrolls: StoredValue<Vec<(Back, i32)>>,
    /// The node's page the map was opened from, by its small map of where
    /// the node is or of a route traced to it, with where that page goes
    /// back to: what the system's back returns to from the map. None once
    /// another page is gone to.
    map_from: StoredValue<Option<(u32, Vec<Back>)>>,
    /// Which scrolling is the latest: one put off while the page is drawn
    /// gives way to another.
    scroll_turn: StoredValue<u32>,
    /// The last page out of the settings, to go back to from them on a wider
    /// screen.
    pub came_from: RwSignal<Page>,
    /// Whether the open node's removal is offered, in its drawer.
    pub removing: RwSignal<bool>,
    /// Whether a route to trace along is being given, in its drawer: from
    /// the radio's own page.
    pub trying_route: RwSignal<bool>,
    /// A route being picked on the map, or picked, for its drawer.
    pub route_pick: RwSignal<Option<RoutePick>>,
    /// Whether the window to add from a link is open.
    pub adding_link: RwSignal<Option<crate::links::LinkWant>>,
    /// A link to add offered from elsewhere, as a contact or a channel
    /// shared in a conversation: the dialog that adds links opens with it.
    pub offered_link: RwSignal<Option<String>>,
    /// A place to show on the map, not a node's.
    pub map_spot: RwSignal<Option<(f64, f64)>>,
    /// A waypoint to show on the map, with its popup open.
    pub map_waypoint: RwSignal<Option<u32>>,
    /// What happened to waypoints, told of over the panel for a while.
    pub notices: RwSignal<Vec<crate::waypoints::Notice>>,
    /// Whether this browser cannot draw vector maps, found as one is first
    /// wanted: its maps are then OpenStreetMap's tiles, whatever the
    /// preference says.
    pub vector_failed: RwSignal<bool>,
    /// Whether that was told and put away.
    pub vector_told: RwSignal<bool>,
    /// Whether part of a map could not be shown: no connection, and not
    /// seen before. Until the daemon reaches the maps' sources again.
    pub map_missing: RwSignal<bool>,
    /// Whether that was told and put away: not told again until the
    /// connection comes back and goes again.
    pub map_missing_told: RwSignal<bool>,
    /// Whether a zone downloaded was seen with more detail than it has, as
    /// `map_missing`: shown with its own.
    pub map_shallow: RwSignal<bool>,
    /// Whether that was told and put away, as `map_missing_told`.
    pub map_shallow_told: RwSignal<bool>,
    /// The zones of maps downloaded, or being: none until read, as the map
    /// settings' page is opened, and then as the daemon tells of them.
    pub map_zones: RwSignal<Option<Vec<meshctl_api::MapZone>>>,
    /// The zone downloaded from here, whose end turns the maps vector, as
    /// they are the only ones that show it.
    pub zone_switch: RwSignal<Option<u32>>,
    /// Whether the drawer that removes many nodes at once is open.
    pub sweeping: RwSignal<bool>,
    /// MeshCore radios whose list of contacts is full, told over the panel.
    pub full: RwSignal<Vec<RadioId>>,
    /// What Meshtastic radios told of their own, over the panel.
    pub radio_notices: RwSignal<Vec<crate::radio_notices::RadioNotice>>,
    /// When each was put away, in milliseconds: not told again for a while,
    /// as a full radio says so with every new node it hears.
    pub full_told: RwSignal<std::collections::BTreeMap<RadioId, f64>>,
    /// Whether the about window is open.
    pub about: RwSignal<bool>,
    /// meshctl's version, and the commit it was built from, once asked.
    pub version: RwSignal<Option<String>>,
    /// A link's LoRa settings, taken for the LoRa tab to put in its form.
    pub lora_from_link: RwSignal<Option<meshctl_api::LoraSettings>>,
    /// Turned whenever what meshctl keeps was cleaned, or how long it keeps
    /// it changed: for the Data page to read it again.
    pub storage_turn: RwSignal<u32>,
    /// The interface the daemon served when first heard, which is this one.
    pub interface: StoredValue<Option<String>>,
    /// Whether the daemon serves another one now: this page is to be
    /// reloaded.
    pub newer: RwSignal<bool>,
    /// Whether the open node's requests are shown, in their drawer.
    pub history: RwSignal<bool>,
    /// Whether the radios are shown to switch the selected one, on a phone.
    pub radio_sheet: RwSignal<bool>,
    /// The node picked on the map, if any.
    pub map_pick: RwSignal<Option<u32>>,
    /// A radio link being worked out on the map, if any.
    pub link: RwSignal<Option<crate::link::LinkTool>>,
    /// What is known of it: being asked, its profile, or why there is none.
    pub link_answer: RwSignal<Option<crate::link::Answer>>,
    /// The coverages kept, once read.
    pub coverages: RwSignal<Option<Vec<meshctl_api::link::Coverage>>>,
    /// The address of each one's image, read once, in the browser.
    pub coverage_urls: RwSignal<std::collections::BTreeMap<i64, String>>,
    /// A node for the map to go to once it is showing, as asked from its page.
    pub map_focus: RwSignal<Option<u32>>,
    /// The node whose last traced route the map shows, if any.
    pub map_route: RwSignal<Option<u32>>,
    /// A route traced before, to show on the map rather than the last one
    /// to its node, while that node's is the route shown.
    pub map_trace: RwSignal<Option<Traceroute>>,
    /// A node's route traced again from the map, and the newest of its
    /// traceroutes then: the map shows none of those, only the new one, as
    /// if it were its first.
    pub map_since: RwSignal<Option<(u32, TracerouteId)>>,
    /// What the open node was asked for, the newest first.
    pub requests: RwSignal<Vec<Request>>,
    /// What the open node last told of each kind.
    pub latest: RwSignal<Option<NodeLatest>>,
    /// What is amiss with the open node.
    pub checks: RwSignal<Vec<NodeCheck>>,
    /// The request or traceroute button pressed last, and on whose page:
    /// the one that shows the radio's wait filling up, kept as pages come
    /// and go.
    pub pressed: RwSignal<Option<(u32, crate::node::ButtonId)>>,
    /// Why the last request or traceroute was not sent.
    pub ask_error: RwSignal<Option<Failure>>,
    /// Whether the token given, typed or kept in this browser, was refused.
    pub token_refused: RwSignal<bool>,
    /// The MeshCore nodes of the selected radio it logs in to now, as asked
    /// for something first: until when, by this browser's clock, in
    /// milliseconds, and how long in all.
    pub logging_in: RwSignal<HashMap<u32, (f64, f64)>>,
    /// The nodes of the selected radio something is being sent to from here
    /// now, each by a count of its own, and whether it has taken long enough
    /// to be said waiting its turn: a MeshCore radio sends one request at a
    /// time, the rest after.
    pub sending: RwSignal<HashMap<u32, (u32, bool)>>,
    /// The nodes the last login to, as asked for something, failed: why,
    /// kept until one goes in.
    pub login_failed: RwSignal<HashMap<u32, Failure>>,
    /// What asked of a node from here was refused the last time, by kind:
    /// why and when, kept until it goes.
    pub ask_refused: RwSignal<HashMap<(u32, RequestKind), (Failure, u32)>>,
    /// The MeshCore nodes of the selected radio whose telemetry it follows,
    /// as read on their pages and told since.
    pub watches: RwSignal<HashMap<u32, meshctl_api::TelemetryWatch>>,
    /// When, by this browser's clock, the selected radio sends each paced
    /// kind of thing again: until then it would drop it.
    pub ready: RwSignal<HashMap<Pace, u32>>,
    /// Bumped each time the selected radio syncs, for what is read only then.
    pub synced: RwSignal<u32>,
    /// Seconds since the epoch, ticking.
    pub now: RwSignal<u32>,
    /// The open room's login: as read or made, while one is under way, or
    /// why the last failed; none while no room is open.
    pub room: RwSignal<Option<RoomState>>,
    /// What was said with the consoles of nodes the radios are logged in to
    /// as their admin, since the page opened: each radio's, each node's.
    pub console: RwSignal<Vec<ConsoleLine>>,
    /// The latest discovery of the nodes a radio hears straight, while the
    /// page is open.
    pub discovery: RwSignal<Option<Discovery>>,
    /// The lines of the log of the radio whose log is open, numbered as
    /// they came: none, while none is.
    pub radio_log: RwSignal<crate::radio_log::Feed>,
    /// The search of the selected radio's messages, as it was left.
    pub search: crate::search::Searching,
}

impl Live {
    fn new() -> Self {
        let radios = RwSignal::new(None::<Vec<Radio>>);
        let selected = RwSignal::new(daemon::last_radio());
        let kind = Memo::new(move |_| {
            let id = selected.get()?;
            radios.with(|radios| radios.as_ref()?.iter().find(|r| r.id == id).map(|r| r.kind))
        });
        Self {
            daemon: RwSignal::new(Daemon::Connecting),
            page: RwSignal::new(Page::Map),
            menu: RwSignal::new(false),
            preferences: RwSignal::new(shown()),
            radios,
            selected,
            kind,
            settings_tab: RwSignal::new(crate::settings::Tab::User),
            node_screen: RwSignal::new(None),
            node_menu_top: StoredValue::new(0),
            node_admin: RwSignal::new(None),
            meshcore_tab: RwSignal::new(crate::meshcore_settings::MeshcoreTab::User),
            meshcore_part: RwSignal::new(crate::meshcore_settings::DevicePart::Device),
            radio_editing: RwSignal::new(Editing::Closed),
            auto_replies: RwSignal::new(None),
            reply_editing: RwSignal::new(crate::auto_replies::ReplyEditing::Closed),
            status: RwSignal::new(None),
            nodes: RwSignal::new(BTreeMap::new()),
            loaded: RwSignal::new(None),
            channels: RwSignal::new(Vec::new()),
            conversations: RwSignal::new(Vec::new()),
            reading: RwSignal::new(false),
            emojis: RwSignal::new(None),
            open: RwSignal::new(None),
            thread: RwSignal::new(Vec::new()),
            thread_first: RwSignal::new(false),
            thread_cut: RwSignal::new(false),
            jump: RwSignal::new(None),
            traceroutes: RwSignal::new(Vec::new()),
            waypoints: RwSignal::new(Vec::new()),
            waypoint_form: RwSignal::new(None),
            map_waypoint: RwSignal::new(None),
            notices: RwSignal::new(Vec::new()),
            vector_failed: RwSignal::new(false),
            vector_told: RwSignal::new(false),
            map_missing: RwSignal::new(false),
            map_missing_told: RwSignal::new(false),
            map_shallow: RwSignal::new(false),
            map_shallow_told: RwSignal::new(false),
            map_zones: RwSignal::new(None),
            zone_switch: RwSignal::new(None),
            sweeping: RwSignal::new(false),
            full: RwSignal::new(Vec::new()),
            radio_notices: RwSignal::new(Vec::new()),
            full_told: RwSignal::new(std::collections::BTreeMap::new()),
            packets: RwSignal::new(Vec::new()),
            packet_filter: RwSignal::new(PacketFilter::default()),
            packets_held: RwSignal::new(Vec::new()),
            packets_paused: RwSignal::new(false),
            packets_away: RwSignal::new(false),
            packets_end: RwSignal::new(false),
            packets_mark: RwSignal::new(0),
            node: RwSignal::new(None),
            back: RwSignal::new(Vec::new()),
            scrolls: StoredValue::new(Vec::new()),
            map_from: StoredValue::new(None),
            scroll_turn: StoredValue::new(0),
            came_from: RwSignal::new(Page::Map),
            history: RwSignal::new(false),
            removing: RwSignal::new(false),
            trying_route: RwSignal::new(false),
            route_pick: RwSignal::new(None),
            adding_link: RwSignal::new(None),
            offered_link: RwSignal::new(None),
            map_spot: RwSignal::new(None),
            about: RwSignal::new(false),
            version: RwSignal::new(None),
            lora_from_link: RwSignal::new(None),
            storage_turn: RwSignal::new(0),
            interface: StoredValue::new(None),
            newer: RwSignal::new(false),
            radio_sheet: RwSignal::new(false),
            map_pick: RwSignal::new(None),
            link: RwSignal::new(None),
            link_answer: RwSignal::new(None),
            coverages: RwSignal::new(None),
            coverage_urls: RwSignal::new(std::collections::BTreeMap::new()),
            map_focus: RwSignal::new(None),
            map_route: RwSignal::new(None),
            map_trace: RwSignal::new(None),
            map_since: RwSignal::new(None),
            requests: RwSignal::new(Vec::new()),
            latest: RwSignal::new(None),
            checks: RwSignal::new(Vec::new()),
            pressed: RwSignal::new(None),
            ask_error: RwSignal::new(None),
            token_refused: RwSignal::new(false),
            logging_in: RwSignal::new(HashMap::new()),
            sending: RwSignal::new(HashMap::new()),
            login_failed: RwSignal::new(HashMap::new()),
            ask_refused: RwSignal::new(HashMap::new()),
            watches: RwSignal::new(HashMap::new()),
            ready: RwSignal::new(HashMap::new()),
            synced: RwSignal::new(0),
            now: RwSignal::new(now()),
            room: RwSignal::new(None),
            console: RwSignal::new(Vec::new()),
            discovery: RwSignal::new(None),
            radio_log: RwSignal::new((None, Vec::new())),
            search: crate::search::Searching::new(),
        }
    }

    /// Whether the live view leaves out what the radio itself sends, as the
    /// preferences say: so by default.
    pub fn packets_hide_own(self) -> bool {
        !self.preferences.with_untracked(|p| p.packets_with_own)
    }

    /// Which packets the live view shows, the radio's own left out if asked
    /// and its node is known.
    pub fn packets_filter(self) -> PacketFilter {
        let own = self
            .status
            .with_untracked(|s| s.as_ref()?.local.as_ref().map(|l| l.num));
        PacketFilter {
            not_from: own.filter(|_| self.packets_hide_own()),
            ..self.packet_filter.get_untracked()
        }
    }

    /// Whether what comes waits apart: the live view paused, or being read
    /// away from its top.
    pub fn packets_holding(self) -> bool {
        self.packets_paused.get_untracked() || self.packets_away.get_untracked()
    }

    /// What came while the live view held still, on top of it.
    pub fn release_packets(self) {
        let held = self
            .packets_held
            .try_update(std::mem::take)
            .unwrap_or_default();
        if held.is_empty() {
            return;
        }
        self.packets.update(|packets| {
            packets.splice(0..0, held);
            packets.truncate(KEPT);
        });
    }

    /// The live view read again, as its filters say: what was held goes, as
    /// it may not be let through now.
    pub async fn reload_packets(self) -> Result<(), Failure> {
        let Some(radio) = self.selected.get_untracked() else {
            return Ok(());
        };
        let filter = self.packets_filter();
        let packets = daemon::packets(radio, None, &filter).await?;
        if self.selected.get_untracked() == Some(radio) && self.packets_filter() == filter {
            self.set_packets(packets);
        }
        Ok(())
    }

    /// The live view's packets, read anew: none of them new.
    fn set_packets(self, packets: Vec<Packet>) {
        self.packets_end.set(packets.len() < daemon::PACKETS_PAGE);
        self.packets_mark.set(
            packets
                .first()
                .map_or(self.packets_mark.get_untracked(), |p| p.id),
        );
        self.packets_held.set(Vec::new());
        self.packets.set(packets);
    }

    /// Shows a page at its top, and closes the bars over it on a narrow
    /// screen.
    pub fn go(self, page: Page) {
        self.leave();
        self.open_page(page);
        self.scroll_to(0);
    }

    /// Goes back to a page: where it was left, scrolled as it was.
    pub fn go_back_to(self, page: Page) {
        self.leave();
        let top = self.left_at(Back::Page(page));
        self.open_page(page);
        self.scroll_to(top);
    }

    /// The page shown, as a step to go back to.
    fn here(self) -> Back {
        match (self.page.get_untracked(), self.node.get_untracked()) {
            (Page::Node, Some(node)) => Back::Node(node),
            (page, _) => Back::Page(page),
        }
    }

    /// Opens a screen of a node's settings from their menu: at its top, the
    /// menu's scroll kept to go back to.
    pub fn open_node_screen(self, id: String) {
        self.node_menu_top
            .set_value(scroller().map_or(0, |main| main.scroll_top()));
        self.node_screen.set(Some(id));
        self.scroll_to(0);
    }

    /// Back to a node's settings' menu from one of its screens, scrolled as
    /// it was left.
    pub fn close_node_screen(self) {
        self.node_screen.set(None);
        self.scroll_to(self.node_menu_top.get_value());
    }

    /// A node's settings' menu, as they open: at its top.
    pub fn reset_node_screen(self) {
        self.node_screen.set(None);
        self.node_menu_top.set_value(0);
    }

    /// Keeps how far down the page shown is scrolled, to come back to it
    /// there.
    fn leave(self) {
        let Some(main) = scroller() else { return };
        let here = self.here();
        let top = main.scroll_top();
        self.scrolls.update_value(|scrolls| {
            scrolls.retain(|(step, _)| *step != here);
            scrolls.push((here, top));
            if scrolls.len() > SCROLLS_KEPT {
                scrolls.remove(0);
            }
        });
    }

    /// How far down a page was left; at its top, if it never was.
    fn left_at(self, step: Back) -> i32 {
        self.scrolls.with_value(|scrolls| {
            scrolls
                .iter()
                .find(|(left, _)| *left == step)
                .map_or(0, |(_, top)| *top)
        })
    }

    /// Scrolls the page to `top` once it is drawn: tried again for a moment
    /// while what it shows is read and it is not that long yet.
    fn scroll_to(self, top: i32) {
        let turn = self.scroll_turn.get_value().wrapping_add(1);
        self.scroll_turn.set_value(turn);
        fn attempt(live: Live, turn: u32, top: i32, left: u32) {
            if live.scroll_turn.get_value() != turn {
                return;
            }
            let Some(main) = scroller() else { return };
            main.set_scroll_top(top);
            if main.scroll_top() + 1 < top && left > 0 {
                set_timeout(
                    move || attempt(live, turn, top, left - 1),
                    Duration::from_millis(50),
                );
            }
        }
        request_animation_frame(move || attempt(self, turn, top, 20));
    }

    /// Shows a page, as it is, and closes the bars over it on a narrow
    /// screen.
    fn open_page(self, page: Page) {
        let from = self.page.get_untracked();
        if crate::phone::back_of(from) != Some(Page::More) && from != Page::More {
            self.came_from.set(from);
        }
        self.page.set(page);
        self.menu.set(false);
        // A page gone to anew: nothing to go back to from it.
        self.back.set(Vec::new());
        // Nor from the map, once it is left.
        if page != Page::Map {
            self.map_from.set_value(None);
        }
    }

    /// The node's page shown, with where it goes back to, if one is: what
    /// the map goes back to, opened from it.
    fn node_page(self) -> Option<(u32, Vec<Back>)> {
        (self.page.get_untracked() == Page::Node)
            .then(|| self.node.get_untracked())
            .flatten()
            .map(|node| (node, self.back.get_untracked()))
    }

    /// Back from the map to the node's page it was opened from, as it was
    /// left, scrolled as it was, going back where it went: the route and the
    /// node picked let go. False when it was not opened from one.
    pub fn back_from_map(self) -> bool {
        let Some((node, back)) = self.map_from.get_value() else {
            return false;
        };
        self.map_from.set_value(None);
        self.map_route.set(None);
        self.map_trace.set(None);
        self.map_since.set(None);
        self.map_pick.set(None);
        let top = self.left_at(Back::Node(node));
        self.show_node(node);
        self.back.set(back);
        self.scroll_to(top);
        true
    }

    /// Shows a place on the map, as one shared in a conversation: no node
    /// picked, and the map gone to it with a pin.
    pub fn show_place(self, lat: f64, lon: f64) {
        self.map_pick.set(None);
        self.map_spot.set(Some((lat, lon)));
        self.go(Page::Map);
    }

    /// Shows a waypoint on the map, with its popup open, the map gone to it.
    pub fn show_waypoint(self, id: u32) {
        self.map_pick.set(None);
        self.map_waypoint.set(Some(id));
        self.go(Page::Map);
    }

    /// The language the interface speaks: the one kept, or the browser's.
    pub fn locale(self) -> Locale {
        self.preferences
            .with_untracked(|p| p.language)
            .map_or_else(crate::language::browser, crate::language::locale)
    }

    /// Shows a route traced to a node on the map, this one rather than its
    /// last: the node picked, with its card, and the map taking in the
    /// route, not gone to the node, which would leave most of it out.
    pub fn show_trace(self, traceroute: Traceroute) {
        let node = traceroute.target;
        let from = self.node_page();
        self.map_trace.set(Some(traceroute));
        self.map_since.set(None);
        self.map_route.set(Some(node));
        self.map_pick.set(Some(node));
        self.go(Page::Map);
        self.map_from.set_value(from);
    }

    /// Shows a node on the map: picked, with its card, and the map gone to
    /// it.
    pub fn show_on_map(self, node: u32) {
        let from = self.node_page();
        self.map_pick.set(Some(node));
        self.map_focus.set(Some(node));
        self.go(Page::Map);
        self.map_from.set_value(from);
    }

    /// Goes back to where the open node's page was opened from: another
    /// node's page, or a page; the nodes list when nothing is known.
    /// Where it was left, scrolled as it was.
    pub fn go_back(self) {
        self.leave();
        let mut back = self.back.get_untracked();
        let to = back.pop().unwrap_or(Back::Page(Page::Nodes));
        let top = self.left_at(to);
        match to {
            Back::Node(node) => {
                self.show_node(node);
                self.back.set(back);
            }
            Back::Page(page) => {
                self.open_page(page);
                // Gone back to, not from the node's page: what it came from
                // before is not known, and back from it goes to the map, not
                // to the node's page again, to and fro.
                self.came_from.set(Page::Map);
            }
        }
        self.scroll_to(top);
    }

    pub fn select(self, radio: RadioId) {
        daemon::set_last_radio(radio);
        // The one left keeps its unread as its conversations had them, not
        // as the daemon said last, before they were read or came: what its
        // button shows until the radios are read again. So does the same one
        // picked again, while it is read anew: not the daemon's old count
        // shown for a moment. Only with its conversations read: they could
        // still be another's.
        if let Some(left) = self
            .selected
            .get_untracked()
            .filter(|&id| self.loaded.get_untracked() == Some(id))
        {
            let unread = self
                .conversations
                .with_untracked(|c| c.iter().filter(|c| !c.muted).map(|c| c.unread).sum());
            self.radios.update(|radios| {
                if let Some(r) = radios.iter_mut().flatten().find(|r| r.id == left) {
                    r.unread = unread;
                }
            });
        }
        self.back.set(Vec::new());
        // What there is of the last one goes: nothing of it is shown as the
        // new one's while that is read.
        self.loaded.set(None);
        // Its channels, conversations and the rest stay until the new one's
        // come, not to empty the lists for a moment; an unnamed channel
        // keeps the name it went by, from what goes now.
        if let Some(name) = untrack(|| crate::chat::unnamed_channel(self)) {
            self.channels.update(|channels| {
                for channel in channels.iter_mut().filter(|c| c.name.is_empty()) {
                    channel.name.clone_from(&name);
                }
            });
        }
        self.status.set(None);
        self.logging_in.set(HashMap::new());
        self.sending.set(HashMap::new());
        self.login_failed.set(HashMap::new());
        self.ask_refused.set(HashMap::new());
        self.watches.set(HashMap::new());
        self.nodes.set(BTreeMap::new());
        self.selected.set(Some(radio));
        self.open.set(None);
        self.thread.set(Vec::new());
        self.thread_cut.set(false);
        self.node.set(None);
        self.requests.set(Vec::new());
        self.map_pick.set(None);
        self.map_route.set(None);
        self.map_trace.set(None);
        self.map_since.set(None);
        self.map_from.set_value(None);
        // The live view's channel and node were the last one's.
        self.packet_filter.update(|f| {
            f.channel = None;
            f.node = None;
        });
        self.packets_held.set(Vec::new());
        if matches!(self.page.get_untracked(), Page::Chat | Page::Node)
            || self.page.get_untracked().is_meshctl()
        {
            self.page.set(Page::Map);
        }
        self.menu.set(false);
        spawn_local(async move {
            let _ = self.refresh_selected().await;
            // The one left, its unread as they are now.
            let _ = self.refresh_radios().await;
        });
    }

    /// Opens a conversation in the chat.
    pub fn open_chat(self, peer: Peer) {
        self.open.set(Some(peer));
        self.thread.set(Vec::new());
        self.thread_cut.set(false);
        self.jump.set(None);
        self.go(Page::Chat);
        spawn_local(async move {
            let _ = self.refresh_thread().await;
        });
    }

    /// Opens a conversation at one of its messages, which glows a moment:
    /// what is around it, the newest perhaps not among it.
    pub fn open_chat_at(self, peer: Peer, id: meshctl_api::MessageId) {
        self.open.set(Some(peer));
        self.thread.set(Vec::new());
        self.jump.set(Some(id));
        self.go(Page::Chat);
        spawn_local(async move {
            let Some(radio) = self.selected.get_untracked() else {
                return;
            };
            let Ok(messages) = daemon::messages_in(radio, peer, daemon::Span::Around(id)).await
            else {
                return;
            };
            if self.selected.get_untracked() != Some(radio)
                || self.open.get_untracked() != Some(peer)
            {
                return;
            }
            // Half each side, as the daemon reads them: fewer, and that side
            // ends there.
            let half = daemon::THREAD_PAGE / 2;
            let newer = messages.iter().filter(|m| m.id > id).count();
            let older = messages.len() - newer;
            self.thread_first.set(older < daemon::THREAD_PAGE - half);
            self.thread_cut.set(newer >= half);
            self.thread.set(messages);
        });
    }

    /// Reads the open conversation's newest messages, from wherever it was
    /// read.
    pub async fn latest_thread(self) -> Result<(), Failure> {
        self.thread_cut.set(false);
        self.jump.set(None);
        self.refresh_thread().await
    }

    /// A message sent from here to the open conversation, in it: at its end,
    /// or, read away from its newest, with the newest read again.
    pub fn add_sent(self, sent: Message) {
        if self.thread_cut.get_untracked() {
            spawn_local(async move {
                let _ = self.latest_thread().await;
            });
            return;
        }
        self.thread.update(|thread| {
            if !thread.iter().any(|m| m.id == sent.id) {
                thread.push(sent);
            }
        });
    }

    /// How many messages a radio has unread: the selected one's as its
    /// conversations say now, once they are its own, read; any other's, and
    /// it until then, as the daemon said last.
    pub fn unread(self, id: RadioId) -> u32 {
        if self.selected.get() == Some(id) && self.loaded.get() == Some(id) {
            self.conversations
                .with(|c| c.iter().filter(|c| !c.muted).map(|c| c.unread).sum())
        } else {
            self.radios.with(|radios| {
                radios
                    .iter()
                    .flatten()
                    .find(|r| r.id == id)
                    .map_or(0, |r| r.unread)
            })
        }
    }

    /// Changes the preferences here at once, and in the daemon for every
    /// other browser.
    pub fn prefer(self, preferences: Preferences) {
        self.preferences.set(preferences);
        spawn_local(async move {
            if let Ok(kept) = daemon::save_preferences(&preferences).await {
                self.preferences.set(kept);
            }
        });
    }

    /// Reads the open conversation's newest messages again; not while it is
    /// read away from them, after a message gone to, which would be lost.
    pub async fn refresh_thread(self) -> Result<(), Failure> {
        let (Some(radio), Some(peer)) = (self.selected.get_untracked(), self.open.get_untracked())
        else {
            return Ok(());
        };
        if self.thread_cut.get_untracked() {
            return Ok(());
        }
        let messages = daemon::messages(radio, peer).await?;
        if self.selected.get_untracked() == Some(radio)
            && self.open.get_untracked() == Some(peer)
            && !self.thread_cut.get_untracked()
        {
            self.thread_first.set(messages.len() < daemon::THREAD_PAGE);
            self.thread.set(messages);
        }
        Ok(())
    }

    async fn refresh_conversations(self) -> Result<(), Failure> {
        let Some(radio) = self.selected.get_untracked() else {
            return Ok(());
        };
        let conversations = daemon::conversations(radio).await?;
        if self.selected.get_untracked() == Some(radio) {
            self.conversations.set(conversations);
        }
        Ok(())
    }

    /// Reads the radios again, and keeps a selection that still exists.
    pub async fn refresh_radios(self) -> Result<(), Failure> {
        let radios = daemon::radios().await?;
        let selected = self.selected.get_untracked();
        if !selected.is_some_and(|id| radios.iter().any(|r| r.id == id)) {
            // The first on the rail, if any is.
            let first = radios
                .iter()
                .find(|r| r.shown)
                .or(radios.first())
                .map(|r| r.id);
            self.selected.set(first);
        }
        self.radios.set(Some(radios));
        Ok(())
    }

    /// Reads what the selected radio knows again.
    pub async fn refresh_selected(self) -> Result<(), Failure> {
        let Some(radio) = self.selected.get_untracked() else {
            self.loaded.set(None);
            self.status.set(None);
            self.nodes.set(BTreeMap::new());
            self.channels.set(Vec::new());
            self.conversations.set(Vec::new());
            self.waypoints.set(Vec::new());
            return Ok(());
        };
        let status = daemon::status(radio).await?;
        let nodes = daemon::nodes(radio).await?;
        let channels = daemon::channels(radio).await?;
        let conversations = daemon::conversations(radio).await?;
        let traceroutes = daemon::traceroutes(radio).await?;
        let waypoints = daemon::waypoints(radio).await?;
        // The live view's, as its filters say: the radio's own node, from
        // what was just read of it.
        let filter = PacketFilter {
            not_from: status
                .local
                .as_ref()
                .map(|l| l.num)
                .filter(|_| self.packets_hide_own()),
            ..self.packet_filter.get_untracked()
        };
        let packets = daemon::packets(radio, None, &filter).await?;
        // The selection may have moved on while we were asking.
        if self.selected.get_untracked() == Some(radio) {
            self.status.set(Some(status));
            self.nodes
                .set(nodes.into_iter().map(|node| (node.num, node)).collect());
            self.channels.set(channels);
            self.conversations.set(conversations);
            self.traceroutes.set(traceroutes);
            self.waypoints.set(waypoints);
            self.set_packets(packets);
            self.loaded.set(Some(radio));
        }
        self.refresh_thread().await
    }

    /// Opens a node's page.
    pub fn open_node(self, node: u32) {
        self.leave();
        // Where it is opened from, to go back to; the same page again is
        // nowhere new.
        let from = match self.page.get_untracked() {
            Page::Node => self.node.get_untracked().map(Back::Node),
            page => Some(Back::Page(page)),
        };
        let mut back = self.back.get_untracked();
        if from != Some(Back::Node(node)) {
            back.extend(from);
        }
        if back.len() > BACK_KEPT {
            back.remove(0);
        }
        self.show_node(node);
        self.back.set(back);
        // Another node's page, at its top.
        self.scroll_to(0);
    }

    /// Back to a node's page from a page it went to for a while, as the map
    /// to pick a route: no step back added, scrolled as it was left.
    pub fn return_to_node(self, node: u32) {
        self.leave();
        let top = self.left_at(Back::Node(node));
        self.show_node(node);
        self.scroll_to(top);
    }

    /// Shows a node's page, and reads what it shows.
    fn show_node(self, node: u32) {
        self.node.set(Some(node));
        self.history.set(false);
        self.trying_route.set(false);
        self.removing.set(false);
        self.requests.set(Vec::new());
        self.latest.set(None);
        self.checks.set(Vec::new());
        self.ask_error.set(None);
        self.go(Page::Node);
        let Some(radio) = self.selected.get_untracked() else {
            return;
        };
        spawn_local(async move {
            if let Ok(requests) = daemon::requests(radio, node).await
                && self.node.get_untracked() == Some(node)
                && self.selected.get_untracked() == Some(radio)
            {
                // The routes traced are kept apart, with every node's.
                let asked = requests
                    .into_iter()
                    .filter(|r| r.kind != RequestKind::Traceroute);
                self.requests.set(asked.collect());
            }
        });
        self.read_waits(radio);
        self.read_latest(radio, node);
        self.read_checks(radio, node);
    }

    /// Reads what the open node last told of each kind.
    fn read_latest(self, radio: RadioId, node: u32) {
        spawn_local(async move {
            if let Ok(latest) = daemon::node_latest(radio, node).await
                && self.node.get_untracked() == Some(node)
                && self.selected.get_untracked() == Some(radio)
            {
                self.latest.set(Some(latest));
            }
        });
    }

    /// Reads what is amiss with the open node.
    fn read_checks(self, radio: RadioId, node: u32) {
        spawn_local(async move {
            if let Ok(checks) = daemon::node_checks(radio, node).await
                && self.node.get_untracked() == Some(node)
                && self.selected.get_untracked() == Some(radio)
            {
                self.checks.set(checks);
            }
        });
    }

    /// Reads how long the radio takes to send each paced kind again.
    fn read_waits(self, radio: RadioId) {
        spawn_local(async move {
            if let Ok(waits) = daemon::waits(radio).await
                && self.selected.get_untracked() == Some(radio)
            {
                let at = now();
                self.ready.set(
                    [Pace::Position, Pace::Telemetry, Pace::Traceroute]
                        .into_iter()
                        .map(|pace| {
                            let wait = u32::try_from(waits.of(pace)).unwrap_or_default();
                            (pace, at + wait)
                        })
                        .collect(),
                );
            }
        });
    }

    /// Something of a pace just sent through the selected radio, here or
    /// from another client: the like waits its interval from now.
    fn paced(self, pace: Pace) {
        let until = now() + u32::try_from(pace.interval()).unwrap_or_default();
        self.ready.update(|ready| {
            let at = ready.entry(pace).or_default();
            *at = (*at).max(until);
        });
    }

    /// How many seconds until the selected radio sends something of a pace
    /// again, by a clock that ticks as often as needed.
    pub fn wait(self, pace: Pace, now: u32) -> u32 {
        self.ready
            .with(|ready| ready.get(&pace).map_or(0, |at| at.saturating_sub(now)))
    }

    /// Asks a node for something, on a channel of the selected radio.
    pub fn ask(self, node: u32, kind: RequestKind, channel: u32) {
        self.ask_over(node, kind, channel, None);
    }

    /// Asks a MeshCore sensor what it kept over the last `seconds`.
    pub fn ask_series(self, node: u32, seconds: u32) {
        self.ask_over(node, RequestKind::Series, 0, Some(seconds));
    }

    fn ask_over(self, node: u32, kind: RequestKind, channel: u32, seconds: Option<u32>) {
        let Some(radio) = self.selected.get_untracked() else {
            return;
        };
        self.ask_error.set(None);
        spawn_local(async move {
            let new = NewRequest {
                node,
                kind,
                channel,
                seconds,
                route: None,
            };
            let count = self.sending_to(node);
            let done = daemon::ask(radio, &new).await;
            self.sent_to(node, count);
            // A login it went first with is over, either way.
            self.login_over(node);
            match done {
                Ok(request) => {
                    self.login_failed.update(|l| {
                        l.remove(&node);
                    });
                    self.ask_refused.update(|r| {
                        r.remove(&(node, kind));
                    });
                    if let Some(pace) = kind.pace() {
                        self.paced(pace);
                    }
                    self.keep_request(request);
                }
                Err(failure) => {
                    if login_failure(&failure) {
                        self.login_failed.update(|l| {
                            l.insert(node, failure);
                        });
                    }
                    self.ask_refused.update(|r| {
                        r.insert((node, kind), (failure, now()));
                    });
                    self.refused(radio, failure);
                }
            }
        });
    }

    /// Whether the radio logs in to a node now, as asked for something.
    pub fn logging_in_to(self, node: u32) -> bool {
        self.logging_in.with(|l| l.contains_key(&node))
    }

    /// Something starts being sent to a node from here: said waiting its turn
    /// once it takes longer than a moment, as the radio sends another first.
    /// Its count, which [`Live::sent_to`] takes.
    fn sending_to(self, node: u32) -> u32 {
        static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let count = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.sending.update(|s| {
            s.insert(node, (count, false));
        });
        set_timeout(
            move || {
                self.sending.update(|s| {
                    if let Some((at, late)) = s.get_mut(&node)
                        && *at == count
                    {
                        *late = true;
                    }
                });
            },
            QUEUED_AFTER,
        );
        count
    }

    /// Something sent to a node from here, or refused: no longer on its way.
    fn sent_to(self, node: u32, count: u32) {
        self.sending.update(|s| {
            if s.get(&node).is_some_and(|(at, _)| *at == count) {
                s.remove(&node);
            }
        });
    }

    /// Whether something is on its way to a node from here.
    pub fn sending_to_now(self, node: u32) -> bool {
        self.sending.with(|s| s.contains_key(&node))
    }

    /// Whether something on its way to a node from here waits its turn: the
    /// radio sends another first.
    pub fn queued_to(self, node: u32) -> bool {
        self.sending
            .with(|s| s.get(&node).is_some_and(|(_, late)| *late))
    }

    /// A login to a node answered, or given up on: no longer waited for.
    pub fn login_over(self, node: u32) {
        self.logging_in.update(|l| {
            l.remove(&node);
        });
    }

    /// Puts a request of the open node in its list, or where it was.
    pub(crate) fn keep_request(self, request: Request) {
        if self.node.get_untracked() != Some(request.node) {
            return;
        }
        self.requests.update(
            |requests| match requests.iter_mut().find(|r| r.id == request.id) {
                Some(kept) => *kept = request,
                None => requests.insert(0, request),
            },
        );
    }

    /// Traces the route to a node from the selected radio, on a channel.
    pub fn trace(self, node: u32, channel: u32) {
        let Some(radio) = self.selected.get_untracked() else {
            return;
        };
        self.ask_error.set(None);
        // On its way from now: what waits for it says so at once.
        let count = self.sending_to(node);
        spawn_local(async move {
            let done = daemon::trace(radio, node, channel, None).await;
            self.sent_to(node, count);
            match done {
                Ok(traceroute) => {
                    // A MeshCore radio sends one whenever asked.
                    if self.kind.get_untracked() != Some(meshctl_api::RadioKind::Meshcore) {
                        self.paced(Pace::Traceroute);
                    }
                    self.keep_traceroute(traceroute);
                }
                Err(failure) => self.refused(radio, failure),
            }
        });
    }

    /// A request or traceroute not sent, and why. Too soon, the waits are
    /// read again: another client may have sent the like.
    fn refused(self, radio: RadioId, failure: Failure) {
        if failure == Failure::Rejected(meshctl_api::ErrorCode::TooSoon) {
            self.read_waits(radio);
        }
        self.ask_error.set(Some(failure));
    }

    /// Forgets what the open node was asked for, but what still waits: here
    /// as in the daemon.
    pub async fn forget_requests(self, node: u32) -> Result<(), Failure> {
        let Some(radio) = self.selected.get_untracked() else {
            return Ok(());
        };
        daemon::forget_requests(radio, node).await?;
        self.requests.update(|requests| {
            requests.retain(|r| r.node != node || r.status == RequestStatus::Pending);
        });
        Ok(())
    }

    /// Forgets the routes traced to a node but the latest and those waiting:
    /// here as in the daemon.
    pub async fn forget_traceroutes(self, node: u32) -> Result<(), Failure> {
        let Some(radio) = self.selected.get_untracked() else {
            return Ok(());
        };
        daemon::forget_traceroutes(radio, node).await?;
        self.traceroutes.update(|traceroutes| {
            let latest = traceroutes
                .iter()
                .filter(|t| t.target == node)
                .map(|t| t.id)
                .max();
            traceroutes.retain(|t| {
                t.target != node || Some(t.id) == latest || t.status == TracerouteStatus::Pending
            });
        });
        Ok(())
    }

    /// Puts a traceroute in the list, or where it was, as it is now.
    pub(crate) fn keep_traceroute(self, traceroute: Traceroute) {
        self.traceroutes.update(|traceroutes| {
            match traceroutes.iter_mut().find(|t| t.id == traceroute.id) {
                Some(kept) => *kept = traceroute,
                None => traceroutes.insert(0, traceroute),
            }
        });
    }

    pub async fn refresh(self) -> Result<(), Failure> {
        self.preferences.set(daemon::preferences().await?);
        self.refresh_radios().await?;
        self.refresh_selected().await
    }

    /// The selected radio, as the daemon last said.
    pub fn selected_radio(self) -> Option<Radio> {
        let id = self.selected.get()?;
        self.radios
            .with(|radios| radios.as_ref()?.iter().find(|r| r.id == id).cloned())
    }

    /// Which mesh the selected radio speaks.
    /// Whether a node of the selected radio is a MeshCore room.
    pub fn is_room(self, node: u32) -> bool {
        self.nodes
            .with(|nodes| nodes.get(&node).and_then(|n| n.role.as_deref()) == Some("ROOM"))
    }

    /// Whether a node of the selected radio is one to write to. A MeshCore
    /// repeater or sensor is not: it drops what it is sent, and takes it as a
    /// command only from its admin, which its console is for.
    pub fn talks(self, node: u32) -> bool {
        self.selected_kind() != Some(RadioKind::Meshcore)
            || !self.nodes.with(|nodes| {
                matches!(
                    nodes.get(&node).and_then(|n| n.role.as_deref()),
                    Some("REPEATER" | "SENSOR")
                )
            })
    }

    /// Reads a room's login, as it is opened or the radio syncs again; not
    /// logged in since the radio connected, with a password kept, it logs in
    /// with it, as once each time the radio connects.
    pub fn read_room(self, node: u32) {
        let Some(radio) = self.selected.get_untracked() else {
            return;
        };
        let same = self
            .room
            .with_untracked(|r| r.as_ref().is_some_and(|r| r.node == node));
        if !same {
            self.room.set(Some(RoomState {
                node,
                login: None,
                busy: false,
                until: None,
                error: None,
            }));
        }
        spawn_local(async move {
            let Ok(login) = daemon::node_login(radio, node).await else {
                return;
            };
            let again = login.access.is_none() && login.remembered;
            self.room.update(|r| {
                if let Some(r) = r.as_mut().filter(|r| r.node == node) {
                    r.login = Some(login);
                }
            });
            if again {
                self.log_in_node(node, None, false);
            }
        });
    }

    /// Logs the selected radio in to a room: with a password, or with the
    /// one kept, or as a guest. Asked for by whoever looks at it, unanswered
    /// along the path the radio knows, it floods once to find another.
    pub fn log_in_node(self, node: u32, password: Option<String>, asked: bool) {
        let Some(radio) = self.selected.get_untracked() else {
            return;
        };
        let mark =
            move |busy: bool, error: Option<Failure>, login: Option<meshctl_api::NodeLogin>| {
                self.room.update(|r| {
                    if let Some(r) = r.as_mut().filter(|r| r.node == node) {
                        r.busy = busy;
                        r.error = error;
                        if login.is_some() {
                            r.login = login;
                        }
                    }
                });
            };
        mark(true, None, None);
        spawn_local(async move {
            let done = daemon::log_in_node(radio, node, password, asked).await;
            self.login_over(node);
            match done {
                Ok(login) => mark(false, None, Some(login)),
                Err(failure) => mark(false, Some(failure), None),
            }
        });
    }

    /// Forgets the password kept for a room, once sure; the login made with
    /// it stays until the radio connects again.
    pub fn forget_node_password(self, node: u32, sure: &str) {
        let Some(radio) = self.selected.get_untracked() else {
            return;
        };
        let sure = web_sys::window()
            .and_then(|w| w.confirm_with_message(sure).ok())
            .unwrap_or(false);
        if !sure {
            return;
        }
        spawn_local(async move {
            if let Ok(login) = daemon::forget_node_password(radio, node).await {
                self.room.update(|r| {
                    if let Some(r) = r.as_mut().filter(|r| r.node == node) {
                        r.login = Some(login);
                    }
                });
            }
        });
    }

    pub fn selected_kind(self) -> Option<RadioKind> {
        self.kind.get()
    }

    fn is_selected(self, radio: RadioId) -> bool {
        self.selected.get_untracked() == Some(radio)
    }

    /// A channel's name, as the radio has it, if it has the channel.
    fn channel_name(self, channel: u32) -> Option<String> {
        self.channels.with_untracked(|channels| {
            channels
                .iter()
                .find(|c| c.index == channel)
                .map(|c| c.name.clone())
        })
    }

    /// With the daemon out of reach nothing is known of the radios' links:
    /// none is taken as up, so nothing is offered that needs one, until a
    /// new session reads them again.
    /// A radio switched off stays so: that is meshctl's own setting, known
    /// without asking.
    fn lose_links(self) {
        let lost = |link: &mut LinkState| {
            if *link != LinkState::Disabled {
                *link = LinkState::Disconnected;
            }
        };
        self.radios.update(|radios| {
            for radio in radios.iter_mut().flatten() {
                lost(&mut radio.link);
            }
        });
        self.status.update(|status| {
            if let Some(status) = status {
                lost(&mut status.link);
            }
        });
    }

    /// The class for a radio's link, as far as is known: with the daemon out
    /// of reach, that, but for a radio switched off.
    pub fn link_class(self, link: LinkState) -> &'static str {
        if self.daemon.get() == Daemon::Connected || link == LinkState::Disabled {
            link_class(link)
        } else {
            "daemon-down"
        }
    }

    /// One connection to the event stream, until it drops.
    async fn session(self) -> Failure {
        let mut events = match Events::open().await {
            Ok((events, teller)) => {
                crate::notify::connected(self, teller);
                events
            }
            Err(failure) => return failure,
        };
        // After ready, not before: nothing is lost in between.
        if let Err(failure) = self.refresh().await {
            return failure;
        }
        self.daemon.set(Daemon::Connected);
        crate::notify::ready(self);

        while let Some(message) = events.next().await {
            let refreshed = match message {
                ServerMessage::Link { radio, link } => {
                    self.radios.update(|radios| {
                        if let Some(r) = radios.iter_mut().flatten().find(|r| r.id == radio) {
                            r.link = link;
                        }
                    });
                    if self.is_selected(radio) {
                        self.status.update(|status| {
                            if let Some(status) = status {
                                status.link = link;
                                // By this browser's clock until it is read
                                // again, as it is once in sync.
                                status.since = Some(i64::from(now()));
                            }
                        });
                    }
                    // In sync: what it said of itself, its short name, is
                    // read again.
                    if link == LinkState::Ready {
                        self.refresh_radios().await
                    } else {
                        Ok(())
                    }
                }
                ServerMessage::Node { radio, node } => {
                    // A radio's own: its battery, on its button and in the
                    // list of radios.
                    self.radios.update(|radios| {
                        if let Some(r) = radios
                            .iter_mut()
                            .flatten()
                            .find(|r| r.id == radio && r.node == Some(node.num))
                        {
                            r.battery_level = node.battery_level;
                        }
                    });
                    if self.is_selected(radio) {
                        self.nodes.update(|nodes| {
                            nodes.insert(node.num, node);
                        });
                    }
                    Ok(())
                }
                // Forgotten by the radio: out of the list, and out of its page
                // if it was open, back where it was opened from.
                ServerMessage::NodeRemoved { radio, node } if self.is_selected(radio) => {
                    self.nodes.update(|nodes| {
                        nodes.remove(&node);
                    });
                    if self.page.get_untracked() == Page::Node
                        && self.node.get_untracked() == Some(node)
                    {
                        self.go_back();
                    }
                    Ok(())
                }
                // All kept of it forgotten: out of what this page has too.
                ServerMessage::ConversationRead { radio, .. }
                | ServerMessage::ConversationMuted { radio, .. }
                    if self.is_selected(radio) =>
                {
                    self.refresh_conversations().await
                }
                // Cleaned away: what shows what was kept, read again.
                ServerMessage::Cleaned { .. } => {
                    self.storage_turn.update(|n| *n += 1);
                    self.refresh_selected().await
                }
                ServerMessage::Retention { .. } => {
                    self.storage_turn.update(|n| *n += 1);
                    Ok(())
                }
                // The connection back: what was missing is not, and the
                // next cut is told again, even if this one was put away.
                ServerMessage::MapsReachable { reachable: true } => {
                    self.map_missing.set(false);
                    self.map_missing_told.set(false);
                    self.map_shallow.set(false);
                    self.map_shallow_told.set(false);
                    Ok(())
                }
                ServerMessage::MapsReachable { .. } => Ok(()),
                ServerMessage::MapZone { zone } => {
                    // Downloaded from here: its maps are vector ones, which
                    // are then shown.
                    if zone.state != meshctl_api::MapZoneState::Downloading
                        && self.zone_switch.get_untracked() == Some(zone.id)
                    {
                        self.zone_switch.set(None);
                        let mut preferences = self.preferences.get_untracked();
                        if preferences.map_engine != meshctl_api::MapEngine::Vector
                            && crate::map::vector_works()
                        {
                            preferences.map_engine = meshctl_api::MapEngine::Vector;
                            self.prefer(preferences);
                        }
                    }
                    self.map_zones.update(|zones| {
                        if let Some(zones) = zones {
                            match zones.iter_mut().find(|z| z.id == zone.id) {
                                Some(kept) => *kept = zone,
                                None => zones.push(zone),
                            }
                        }
                    });
                    Ok(())
                }
                ServerMessage::MapZoneGone { id } => {
                    self.map_zones.update(|zones| {
                        if let Some(zones) = zones {
                            zones.retain(|z| z.id != id);
                        }
                    });
                    Ok(())
                }
                ServerMessage::MessagesForgotten { radio, ids } if self.is_selected(radio) => {
                    self.thread.update(|t| t.retain(|m| !ids.contains(&m.id)));
                    Ok(())
                }
                // A channel emptied, or a conversation with a node gone.
                ServerMessage::ConversationForgotten { radio, peer } if self.is_selected(radio) => {
                    // A channel or a room is emptied and stays; a
                    // conversation with a node goes.
                    let goes = matches!(peer, Peer::Node { node } if !self.is_room(node));
                    if self.open.get_untracked() == Some(peer) {
                        self.thread.set(Vec::new());
                        self.thread_cut.set(false);
                        if goes {
                            self.open.set(None);
                            if self.page.get_untracked() == Page::Chat {
                                self.go(Page::Chats);
                            }
                        }
                    }
                    if goes {
                        self.conversations.update(|c| c.retain(|c| c.peer != peer));
                    }
                    self.refresh_conversations().await
                }
                ServerMessage::NodeForgotten { radio, node } if self.is_selected(radio) => {
                    let peer = Peer::Node { node };
                    self.requests.update(|r| r.retain(|r| r.node != node));
                    self.traceroutes.update(|t| t.retain(|t| t.target != node));
                    self.conversations.update(|c| c.retain(|c| c.peer != peer));
                    self.packets.update(|p| p.retain(|p| p.from != node));
                    self.packets_held.update(|p| p.retain(|p| p.from != node));
                    if self.open.get_untracked() == Some(peer) {
                        self.open.set(None);
                        self.thread.set(Vec::new());
                        self.thread_cut.set(false);
                        if self.page.get_untracked() == Page::Chat {
                            self.go(Page::Chats);
                        }
                    }
                    Ok(())
                }
                ServerMessage::Waypoint { radio, waypoint } if self.is_selected(radio) => {
                    self.waypoints.update(|waypoints| {
                        waypoints.retain(|w| w.id != waypoint.id);
                        waypoints.insert(0, waypoint);
                    });
                    Ok(())
                }
                ServerMessage::WaypointGone { radio, id } if self.is_selected(radio) => {
                    self.waypoints
                        .update(|waypoints| waypoints.retain(|w| w.id != id));
                    Ok(())
                }
                ServerMessage::MqttProxy { radio, proxy } => {
                    if self.is_selected(radio) {
                        self.status.update(|status| {
                            if let Some(status) = status {
                                status.mqtt_proxy = proxy;
                            }
                        });
                    }
                    Ok(())
                }
                ServerMessage::Clock { radio, clock } => {
                    if self.is_selected(radio) {
                        self.status.update(|status| {
                            if let Some(status) = status {
                                status.clock = clock;
                            }
                        });
                    }
                    Ok(())
                }
                ServerMessage::Synced { radio } if self.is_selected(radio) => {
                    self.synced.update(|n| *n += 1);
                    self.refresh_selected().await
                }
                ServerMessage::Message { radio, message } if self.is_selected(radio) => {
                    let peer = peer_of(&message);
                    let open = self.open.get_untracked();
                    if open == Some(peer) {
                        let cut = self.thread_cut.get_untracked();
                        // One already shown, as one of ours that waited its
                        // turn and went, is as it is now: its packet id the
                        // radio's, which replies and reactions name.
                        self.thread.update(|thread| {
                            match thread.iter_mut().find(|m| m.id == message.id) {
                                Some(shown) => *shown = message,
                                // Read away from the newest, it comes with them.
                                None if cut => {}
                                None => thread.push(message),
                            }
                        });
                    } else if let (
                        Some(Peer::Channel { channel: open }),
                        Peer::Channel { channel: heard },
                    ) = (open, peer)
                        && self.channel_name(open) == self.channel_name(heard)
                    {
                        // The very same channel in two slots is one
                        // conversation, which says the first slot: the one
                        // open may be the other. The very same is named the
                        // same; two only named the same cost a reading more.
                        if let Err(failure) = self.refresh_thread().await {
                            return failure;
                        }
                    }
                    self.refresh_conversations().await
                }
                ServerMessage::MessageStatus {
                    radio,
                    id,
                    status,
                    error,
                    via_mqtt,
                } if self.is_selected(radio) => {
                    self.thread.update(|thread| {
                        if let Some(message) = thread.iter_mut().find(|m| m.id == id) {
                            message.status = status;
                            message.error = error;
                            message.via_mqtt = via_mqtt;
                        }
                    });
                    Ok(())
                }
                ServerMessage::MessageHeard {
                    radio,
                    id,
                    heard,
                    repeaters,
                    scope,
                } if self.is_selected(radio) => {
                    self.thread.update(|thread| {
                        if let Some(message) = thread.iter_mut().find(|m| m.id == id) {
                            message.heard = heard;
                            message.repeaters = repeaters;
                            message.scope = scope;
                        }
                    });
                    Ok(())
                }
                ServerMessage::Console {
                    radio,
                    node,
                    text,
                    at,
                    command,
                } => {
                    self.console.update(|lines| {
                        let answer = ConsoleLine {
                            radio,
                            node,
                            mine: false,
                            paired: command.is_some(),
                            text,
                            at,
                        };
                        let Some(command) = command else {
                            lines.push(answer);
                            return;
                        };
                        // After the command it answers, the first sent and not
                        // answered yet; one sent elsewhere, with it.
                        let sent = lines.iter().position(|l| {
                            l.mine
                                && !l.paired
                                && l.radio == radio
                                && l.node == node
                                && l.text == command
                        });
                        match sent {
                            Some(at) => {
                                lines[at].paired = true;
                                lines.insert(at + 1, answer);
                            }
                            None => {
                                lines.push(ConsoleLine {
                                    radio,
                                    node,
                                    mine: true,
                                    paired: true,
                                    text: command,
                                    at,
                                });
                                lines.push(answer);
                            }
                        }
                    });
                    Ok(())
                }
                ServerMessage::Discovered {
                    radio,
                    tag,
                    node,
                    public_key,
                    role,
                    snr_there,
                    snr_back,
                    rssi,
                } => {
                    self.discovery.update(|discovery| {
                        let Some(d) = discovery
                            .as_mut()
                            .filter(|d| d.radio == radio && d.tag.is_none_or(|ours| ours == tag))
                        else {
                            return;
                        };
                        // A node answers once; heard again, the latest.
                        d.found.retain(|(_, f)| f.node != node);
                        d.found.push((
                            tag,
                            Found {
                                node,
                                public_key,
                                role,
                                snr_there,
                                snr_back,
                                rssi,
                            },
                        ));
                    });
                    Ok(())
                }
                ServerMessage::LoginWaiting {
                    radio,
                    node,
                    wait_ms,
                } if self.is_selected(radio) => {
                    let until = js_sys::Date::now() + f64::from(wait_ms);
                    // Any login, as one asked for something goes first.
                    self.logging_in.update(|l| {
                        l.insert(node, (until, f64::from(wait_ms)));
                    });
                    // Over once its answer comes, here; one another client
                    // waits for, once its time is up, as the daemon gives
                    // up on it then.
                    set_timeout(
                        move || {
                            self.logging_in.update(|l| {
                                if l.get(&node).is_some_and(|(at, _)| *at == until) {
                                    l.remove(&node);
                                }
                            });
                        },
                        Duration::from_millis(u64::from(wait_ms) + LOGIN_GRACE_MS),
                    );
                    self.room.update(|r| {
                        if let Some(r) = r.as_mut().filter(|r| r.node == node && r.busy) {
                            r.until = Some((until, f64::from(wait_ms)));
                        }
                    });
                    Ok(())
                }
                ServerMessage::TelemetryWatch { radio, node, watch } if self.is_selected(radio) => {
                    self.watches.update(|w| match watch {
                        Some(watch) => {
                            w.insert(node, watch);
                        }
                        None => {
                            w.remove(&node);
                        }
                    });
                    Ok(())
                }
                ServerMessage::Request { radio, request } if self.is_selected(radio) => {
                    if request.status == RequestStatus::Pending
                        && let Some(pace) = request.kind.pace()
                    {
                        self.paced(pace);
                    }
                    // A traceroute among the routes traced, of any node, for
                    // the map too; the rest, the open node's.
                    match Traceroute::of(&request) {
                        Some(traceroute) => self.keep_traceroute(traceroute),
                        None => self.keep_request(request),
                    }
                    Ok(())
                }
                ServerMessage::Packet { radio, packet } if self.is_selected(radio) => {
                    // Something new from the open node that its page shows.
                    if self.node.get_untracked() == Some(packet.from) {
                        match packet.port.as_deref() {
                            Some("NODEINFO_APP") => {
                                self.read_latest(radio, packet.from);
                                self.read_checks(radio, packet.from);
                            }
                            Some("POSITION_APP" | "TELEMETRY_APP" | "NEIGHBORINFO_APP") => {
                                self.read_latest(radio, packet.from);
                            }
                            _ => {}
                        }
                    }
                    // In the live view if it lets it through: on top, or apart
                    // while it holds still. One already there, as MeshCore's
                    // is when another copy of it comes, stays where it is.
                    if self.packets_filter().lets(&packet) {
                        let id = packet.id;
                        let at = |list: RwSignal<Vec<Packet>>| {
                            list.with_untracked(|l| l.iter().position(|p| p.id == id))
                                .map(|at| (list, at))
                        };
                        if let Some((list, at)) = at(self.packets_held).or_else(|| at(self.packets))
                        {
                            list.update(|packets| packets[at] = packet);
                        } else {
                            let list = if self.packets_holding() {
                                self.packets_held
                            } else {
                                self.packets
                            };
                            list.update(|packets| {
                                packets.insert(0, packet);
                                packets.truncate(KEPT);
                            });
                        }
                    }
                    Ok(())
                }
                // The first heard is this page's; another, a newer meshctl.
                ServerMessage::Interface { build } => {
                    match self.interface.get_value() {
                        None => self.interface.set_value(Some(build)),
                        Some(first) if first != build => self.newer.set(true),
                        Some(_) => {}
                    }
                    Ok(())
                }
                ServerMessage::Preferences { preferences } => {
                    self.preferences.set(preferences);
                    Ok(())
                }
                ServerMessage::Notification { notification } => {
                    // A waypoint shared: told over the panel too. A fence
                    // crossed is, as it comes on its own.
                    if let Some(waypoint) = notification
                        .waypoint
                        .as_ref()
                        .filter(|w| w.event == meshctl_api::WaypointEvent::Shared)
                    {
                        let (icon, name) = notification
                            .text
                            .as_deref()
                            .and_then(|t| t.split_once(' '))
                            .map_or((String::new(), String::new()), |(i, n)| {
                                (i.to_owned(), n.to_owned())
                            });
                        crate::waypoints::tell(
                            self,
                            notification.radio,
                            waypoint.id,
                            notification.sender.clone(),
                            icon,
                            name,
                            waypoint.event,
                        );
                    }
                    crate::notify::show(self, notification);
                    Ok(())
                }
                ServerMessage::FenceCrossed {
                    radio,
                    waypoint,
                    crossing,
                    asked,
                    who,
                    icon,
                    name,
                } => {
                    if self.is_selected(radio) {
                        self.waypoints.update(|waypoints| {
                            if let Some(w) = waypoints.iter_mut().find(|w| w.id == waypoint) {
                                w.crossings.insert(0, crossing);
                                w.crossings.truncate(meshctl_api::waypoints::CROSSINGS_TOLD);
                            }
                        });
                    }
                    // Kept all the same; told of as the fence asks.
                    if asked {
                        crate::waypoints::tell(
                            self,
                            radio,
                            waypoint,
                            who,
                            icon,
                            name,
                            if crossing.entered {
                                meshctl_api::WaypointEvent::Entered
                            } else {
                                meshctl_api::WaypointEvent::Left
                            },
                        );
                    }
                    Ok(())
                }
                ServerMessage::ContactsFull { radio } => {
                    crate::waypoints::tell_full(self, radio);
                    Ok(())
                }
                ServerMessage::RadioLog { radio, line } => {
                    self.radio_log.update(|(open, lines)| {
                        if *open == Some(radio) {
                            let n = lines.last().map_or(0, |(n, _)| n + 1);
                            lines.push((n, line));
                            if lines.len() > crate::radio_log::SHOWN {
                                let over = lines.len() - crate::radio_log::SHOWN;
                                lines.drain(..over);
                            }
                        }
                    });
                    Ok(())
                }
                ServerMessage::RadioNotice {
                    radio,
                    kind,
                    message,
                    ..
                } => {
                    crate::radio_notices::tell(self, radio, kind, message);
                    Ok(())
                }
                ServerMessage::Radios | ServerMessage::Lagged => self.refresh().await,
                // Another radio's messages, come or read: how many it has
                // unread, on its button.
                ServerMessage::Message { .. }
                | ServerMessage::ConversationRead { .. }
                | ServerMessage::ConversationMuted { .. } => self.refresh_radios().await,
                _ => Ok(()),
            };
            if let Err(failure) = refreshed {
                return failure;
            }
        }
        Failure::Unreachable
    }
}

/// Follows the daemon for as long as the page is open.
fn follow(live: Live) {
    spawn_local(async move {
        loop {
            match live.session().await {
                Failure::Unauthorized => {
                    // Refused, when one was given: not the one it asks.
                    live.token_refused.set(daemon::token().is_some());
                    live.daemon.set(Daemon::NeedsToken);
                    // Until a token is given.
                    while live.daemon.get_untracked() == Daemon::NeedsToken {
                        sleep(Duration::from_millis(300)).await;
                    }
                }
                Failure::Unreachable | Failure::Rejected(_) => {
                    live.daemon.set(Daemon::Unreachable);
                    live.lose_links();
                    sleep(RETRY).await;
                }
            }
            live.daemon.set(Daemon::Connecting);
        }
    });
    spawn_local(async move {
        loop {
            sleep(CLOCK_TICK).await;
            live.now.set(now());
        }
    });
}

pub fn now() -> u32 {
    // Milliseconds as an f64, which holds them exactly for a long while yet.
    (js_sys::Date::now() / 1000.0) as u32
}

/// The preferences the page came in, as the daemon put them on `<html>`: what
/// the interface starts from until it has them, so that it does not paint
/// itself in the defaults' colours in between. The rest, the defaults.
fn shown() -> Preferences {
    let root = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.document_element());
    let get = |name: &str| root.as_ref().and_then(|root| root.get_attribute(name));
    Preferences {
        theme: match get("data-theme").as_deref() {
            Some("light") => Theme::Light,
            Some("dark") => Theme::Dark,
            _ => Theme::System,
        },
        accent: match get("data-accent").as_deref() {
            Some("blue") => Accent::Blue,
            Some("teal") => Accent::Teal,
            Some("violet") => Accent::Violet,
            Some("coral") => Accent::Coral,
            Some("gray") => Accent::Gray,
            _ => Accent::Amber,
        },
        map_theme: match get("data-map-theme").as_deref() {
            Some("light") => MapTheme::Light,
            Some("dark") => MapTheme::Dark,
            _ => MapTheme::Page,
        },
        map_engine: match get("data-map-engine").as_deref() {
            Some("vector") => MapEngine::Vector,
            _ => MapEngine::Png,
        },
        map_colors: match get("data-map-colors").as_deref() {
            Some("gray") => MapColors::Gray,
            Some("vivid") => MapColors::Vivid,
            _ => MapColors::Full,
        },
        ..Preferences::default()
    }
}

/// Puts the preferences on `<html>`, where the style sheet reads them, as the
/// daemon already did when it served the page.
fn show(preferences: Preferences) {
    let Some(root) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.document_element())
    else {
        return;
    };
    let set = |name: &str, value: Option<&str>| {
        let _ = match value {
            Some(value) => root.set_attribute(name, value),
            None => root.remove_attribute(name),
        };
    };
    set(
        "data-theme",
        match preferences.theme {
            Theme::System => None,
            Theme::Light => Some("light"),
            Theme::Dark => Some("dark"),
        },
    );
    set(
        "data-accent",
        Some(match preferences.accent {
            Accent::Amber => "amber",
            Accent::Blue => "blue",
            Accent::Teal => "teal",
            Accent::Violet => "violet",
            Accent::Coral => "coral",
            Accent::Gray => "gray",
        }),
    );
    set(
        "data-map-theme",
        match preferences.map_theme {
            MapTheme::Page => None,
            MapTheme::Light => Some("light"),
            MapTheme::Dark => Some("dark"),
        },
    );
    set(
        "data-map-engine",
        match preferences.map_engine {
            MapEngine::Png => None,
            MapEngine::Vector => Some("vector"),
        },
    );
    set(
        "data-map-colors",
        match preferences.map_colors {
            MapColors::Full => None,
            MapColors::Gray => Some("gray"),
            MapColors::Vivid => Some("vivid"),
        },
    );
    // The tab's icon in the accent, drawn here: the daemon's `/favicon.svg`
    // is too, but the service worker may hand out the one it kept before.
    if let Ok(Some(icon)) = root.query_selector(r#"link[rel="icon"]"#) {
        let svg = meshctl_api::mark::accent_icon(preferences.accent);
        let _ = icon.set_attribute("href", &meshctl_api::mark::data_url(&svg));
    }
}

#[component]
pub fn App() -> impl IntoView {
    view! {
        // The language is a preference meshctl keeps, for every browser: not a
        // cookie of this one's, which would outlive it being changed.
        <I18nContextProvider enable_cookie=false>
            <Shell />
        </I18nContextProvider>
    }
}

#[component]
fn Shell() -> impl IntoView {
    let i18n = use_i18n();
    let live = Live::new();
    provide_context(live);
    crate::notify::watch(live);
    crate::map::watch_vector(live);
    crate::phone::wire_back(live);
    crate::phone::wire_history(live);
    follow(live);

    Effect::new(move |_| {
        let preferences = live.preferences.get();
        show(preferences);
        i18n.set_locale(
            preferences
                .language
                .map_or_else(crate::language::browser, crate::language::locale),
        );
    });

    // With no radios yet, the welcome, over the whole screen: the bars would
    // have nothing to hold. It stays while the radio added in it links, and
    // gives way to meshctl's own settings, which may be gone to before.
    let welcoming = RwSignal::new(None::<RadioId>);
    let welcome = Memo::new(move |_| {
        welcoming.get().is_some()
            || (live.radios.with(|r| r.as_ref().map(Vec::len)) == Some(0)
                && live.daemon.get() != Daemon::NeedsToken
                && !live.page.get().is_meshctl())
    });
    // Asked for its token, it too over the whole screen, as nothing else
    // can be read without it.
    let needs_token = Memo::new(move |_| live.daemon.get() == Daemon::NeedsToken);
    // Not known yet whether there are radios: neither the interface nor the
    // welcome, the one giving way to the other as soon as it is; unless the
    // daemon cannot be reached, which the interface says.
    let undecided = Memo::new(move |_| {
        live.radios.with(Option::is_none)
            && live.daemon.get() != Daemon::Unreachable
            && !live.page.get().is_meshctl()
    });
    move || {
        if needs_token.get() {
            view! { <crate::welcome::TokenScreen /> }.into_any()
        } else if undecided.get() {
            view! { <div class="welcome-screen"></div> }.into_any()
        } else if welcome.get() {
            view! { <crate::welcome::Welcome welcoming /> }.into_any()
        } else {
            view! { <Frame /> }.into_any()
        }
    }
}

/// The interface: the two bars aside, or the tabs at the foot, and the page.
#[component]
fn Frame() -> impl IntoView {
    let live = expect_context::<Live>();
    crate::search::wire_key(live);
    let class = move || {
        if live.menu.get() {
            "app menu-open"
        } else {
            "app"
        }
    };
    view! {
        // On a wide screen the map takes the whole page, without the bar over
        // it: what that would say, its nodes' cards say. The style sheet
        // decides, by the width.
        // A phone has a bar of tabs at the foot instead of the two aside, but
        // in a conversation, which takes the whole screen to write.
        <div
            class=class
            class:on-map=move || live.page.get() == Page::Map
            class:in-chat=move || live.page.get() == Page::Chat
        >
            <Rail />
            <Sidebar />
            // Over the page while the bars are open on a narrow screen: a touch
            // anywhere off them closes them.
            <button
                class="menu-backdrop"
                tabindex="-1"
                aria-hidden="true"
                on:click=move |_| live.menu.set(false)
            ></button>
            <div class="page">
                <Topbar />
                <main>
                    <Content />
                </main>
                <crate::waypoints::Notices />
            </div>
            <crate::phone::TabBar />
            <crate::phone::RadioSheet />
            <crate::links::LinkAdder />
            // At the root, as every dialog, over all the rest: within the
            // map, the phone's tab bar went over it.
            <crate::waypoints::WaypointForm />
            <crate::about::AboutDialog />
            <Newer />
        </div>
    }
}

/// That the daemon serves a newer interface than this page runs: to reload
/// it, which it does not on its own, not to lose what is being written.
#[component]
fn Newer() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let reload = |_| {
        if let Some(window) = web_sys::window() {
            let _ = window.location().reload();
        }
    };
    move || {
        live.newer.get().then(|| {
            view! {
                <div class="newer" role="status">
                    <span class="newer-words">
                        <strong>{t!(i18n, newer_title)}</strong>
                        <span>{t!(i18n, newer_text)}</span>
                    </span>
                    <button type="button" class="primary" on:click=reload>
                        {t!(i18n, newer_reload)}
                    </button>
                </div>
            }
        })
    }
}

/// What the page shows.
#[component]
fn Content() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    // What to show, worked out apart: the daemon going up and down, or the
    // radios being read again, leave the page as it is unless it changes.
    // Otherwise the map would be built anew on every retry.
    let shown = Memo::new(move |_| {
        match (
            live.daemon.get(),
            live.radios.with(|r| r.as_ref().map(Vec::len)),
            live.page.get(),
        ) {
            (Daemon::NeedsToken, _, _) => Shown::Nothing,
            (Daemon::Unreachable, None, _) => Shown::Down,
            (_, None, _) => Shown::Nothing,
            (_, _, Page::Preferences) => Shown::Page(Page::Preferences),
            (_, _, Page::Radios) => Shown::Page(Page::Radios),
            (_, _, Page::AutoReplies) => Shown::Page(Page::AutoReplies),
            (_, _, Page::Notifications) => Shown::Page(Page::Notifications),
            (_, _, Page::MapSettings) => Shown::Page(Page::MapSettings),
            (_, _, Page::Data) => Shown::Page(Page::Data),
            // The welcome, over the whole screen, instead.
            (_, Some(0), _) => Shown::Nothing,
            (_, Some(_), page) => Shown::Page(page),
        }
    });
    move || match shown.get() {
        Shown::Down => view! {
            <EmptyState
                icon=crate::empty::SERVER_OFF
                title=t!(i18n, empty_daemon_title).into_any()
                text=t!(i18n, empty_daemon_text).into_any()
            />
        }
        .into_any(),
        Shown::Nothing => ().into_any(),
        Shown::Page(Page::Preferences) => view! { <PreferencesView /> }.into_any(),
        Shown::Page(Page::Radios) => view! { <RadiosView /> }.into_any(),
        Shown::Page(Page::AutoReplies) => {
            view! { <crate::auto_replies::AutoRepliesView /> }.into_any()
        }
        Shown::Page(Page::Notifications) => {
            view! { <crate::notifications::NotificationsView /> }.into_any()
        }
        Shown::Page(Page::MapSettings) => {
            view! { <crate::map_settings::MapSettingsView /> }.into_any()
        }
        Shown::Page(Page::Data) => view! { <crate::storage::DataView /> }.into_any(),
        Shown::Page(Page::Map) => view! { <MapView /> }.into_any(),
        Shown::Page(Page::Nodes) => view! { <MeshView /> }.into_any(),
        Shown::Page(Page::Chat) => view! { <ChatView /> }.into_any(),
        Shown::Page(Page::Node) => view! { <NodeView /> }.into_any(),
        Shown::Page(Page::Packets) => view! { <PacketsView /> }.into_any(),
        Shown::Page(Page::Search) => view! { <crate::search::SearchView /> }.into_any(),
        Shown::Page(Page::RadioSettings) => view! { <SettingsView /> }.into_any(),
        Shown::Page(Page::Channels) => view! { <SettingsView channels=true /> }.into_any(),
        Shown::Page(Page::NodeSettings) => {
            let live = expect_context::<Live>();
            (move || live.node.get().map(|node| view! { <SettingsView node /> })).into_any()
        }
        Shown::Page(Page::Chats) => view! { <crate::phone::ChatsView /> }.into_any(),
        Shown::Page(Page::More) => view! { <crate::phone::MoreView /> }.into_any(),
    }
}

/// What [`Content`] shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    Down,
    Nothing,
    Page(Page),
}

const CHEVRON: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/chevron-down.svg");
const GEAR: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/settings.svg");
const TRASH: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/trash.svg");
const HISTORY: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/history.svg");
const DOWNLOAD: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/download.svg");
const ROUTE: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/route.svg");
const BELL_OFF: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/bell-off.svg");
const BELL_ON: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/bell.svg");
const DOTS_VERTICAL: &str =
    include_str!("../vendor/tabler-icons-3.51.0/icons/outline/dots-vertical.svg");
const MESSAGE: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/message.svg");
const PLUS: &str = include_str!("../vendor/tabler-icons-3.51.0/icons/outline/plus.svg");

/// The first bar: the radios, and meshctl's own settings.
#[component]
fn Rail() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    // Those to be shown, in their order.
    let radios = move || {
        let radios = live.radios.get().unwrap_or_default();
        radios.into_iter().filter(|r| r.shown).collect::<Vec<_>>()
    };
    let settings_class = move || {
        if live.page.get().is_meshctl() {
            "rail-button active"
        } else {
            "rail-button"
        }
    };
    view! {
        <nav class="rail" aria-label=move || t_string!(i18n, nav_radios)>
            <crate::about::Logo class="logo" />
            <span class="rail-rule"></span>
            <For
                each=radios
                key=|radio| {
                    (radio.id, radio.name.clone(), radio.badge.clone(), radio.short_name.clone())
                }
                let:radio
            >
                <RadioButton
                    id=radio.id
                    name=radio.name.clone()
                    badge=radio.badge.clone()
                    short=radio.short_name.clone()
                />
            </For>
            <span class="rail-space"></span>
            <button
                class=settings_class
                title=move || t_string!(i18n, nav_meshctl_settings)
                aria-label=move || t_string!(i18n, nav_meshctl_settings)
                // meshctl's settings open on the radios, the most of them.
                on:click=move |_| {
                    if !live.page.get_untracked().is_meshctl() {
                        live.radio_editing.set(Editing::Closed);
                        live.go(Page::Radios);
                    }
                }
                inner_html=GEAR
            ></button>
        </nav>
    }
}

#[component]
fn RadioButton(
    id: RadioId,
    name: String,
    badge: meshctl_api::Badge,
    short: Option<String>,
) -> impl IntoView {
    let live = expect_context::<Live>();
    let link = move || {
        live.radios.with(|radios| {
            radios
                .iter()
                .flatten()
                .find(|r| r.id == id)
                .map_or(LinkState::Disconnected, |r| r.link)
        })
    };
    let colored = if badge.color.is_some() {
        " colored"
    } else {
        ""
    };
    let class = move || {
        let active = live.selected.get() == Some(id) && !live.page.get().is_meshctl();
        let active = if active { " active" } else { "" };
        format!("rail-button radio{colored}{active}")
    };
    let style = badge::style(&badge);
    view! {
        <button
            class=class
            style=style
            title=name.clone()
            aria-label=name.clone()
            on:click=move |_| live.select(id)
        >
            <Face name=name.clone() badge=badge.clone() short=short.clone() />
            <span class=move || format!("dot {}", live.link_class(link()))></span>
            {move || {
                let unread = live.unread(id);
                (unread > 0).then(|| view! { <span class="unread">{unread_count(unread)}</span> })
            }}
        </button>
    }
}

/// The second bar: what there is of the selected radio, or of meshctl's own
/// settings.
#[component]
fn Sidebar() -> impl IntoView {
    let live = expect_context::<Live>();
    view! {
        <aside class="sidebar">
            {move || {
                if live.page.get().is_meshctl() {
                    view! { <MeshctlSidebar /> }.into_any()
                } else {
                    view! { <RadioSidebar /> }.into_any()
                }
            }}
        </aside>
    }
}

#[component]
fn MeshctlSidebar() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let item = move |page: Page| {
        let class = move || {
            if live.page.get() == page {
                "item active"
            } else {
                "item"
            }
        };
        let label = move || match page {
            Page::Preferences => t!(i18n, prefs_title).into_any(),
            Page::MapSettings => t!(i18n, map_settings_title).into_any(),
            Page::Data => t!(i18n, data_title).into_any(),
            Page::AutoReplies => t!(i18n, replies_title).into_any(),
            Page::Notifications => t!(i18n, notifications_title).into_any(),
            _ => t!(i18n, radios_title).into_any(),
        };
        // The radios' page opens on their list, the editor closed; the
        // replies' too.
        let open = move |_| {
            if page == Page::Radios && live.page.get_untracked() != page {
                live.radio_editing.set(Editing::Closed);
            }
            if page == Page::AutoReplies && live.page.get_untracked() != page {
                live.reply_editing
                    .set(crate::auto_replies::ReplyEditing::Closed);
            }
            live.go(page);
        };
        view! { <button class=class on:click=open>{label}</button> }
    };
    view! {
        <header class="sidebar-head">
            <h1>"meshctl"</h1>
            <span class="dim">{t!(i18n, nav_meshctl_settings)}</span>
        </header>
        <div class="sidebar-body">
            {item(Page::Radios)} {item(Page::AutoReplies)} {item(Page::Notifications)}
            {item(Page::MapSettings)} {item(Page::Data)} {item(Page::Preferences)}
        </div>
        <crate::about::AboutFoot />
    }
}

#[component]
fn RadioSidebar() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let page_item = move |page: Page| {
        let class = move || {
            if live.page.get() == page {
                "item active"
            } else {
                "item"
            }
        };
        let icon = match page {
            Page::Map => crate::phone::MAP,
            Page::Nodes => crate::phone::ANTENNA,
            _ => crate::phone::ACTIVITY,
        };
        let (label, count) = match page {
            Page::Map => (
                t!(i18n, page_map).into_any(),
                Some(Signal::derive(move || crate::map::shown(live))),
            ),
            Page::Nodes => (
                t!(i18n, nodes_title).into_any(),
                // As many as the list has: those heard, not the radio's own,
                // and those its filters let through.
                Some(Signal::derive(move || crate::mesh::listed(live))),
            ),
            _ => (t!(i18n, page_packets).into_any(), None),
        };
        view! {
            <button class=class on:click=move |_| live.go(page)>
                <span class="page-icon" inner_html=icon></span>
                {label}
                {count.map(|count| view! { <span class="count">{count}</span> })}
            </button>
        }
    };

    view! {
        <Show when=move || live.selected.get().is_some()>
            <RadioHead />
            // The radio's pages, always there; its conversations under
            // them, scrolled on their own however many there are.
            <nav class="sidebar-pages">
                {page_item(Page::Map)}
                {page_item(Page::Nodes)}
                {page_item(Page::Packets)}
                <crate::search::SearchItem />
            </nav>
            <div class="sidebar-body">
                <Conversations />
            </div>
            <LocalFoot />
        </Show>
    }
}

/// The selected radio's conversations, in their sections: its channels, its
/// rooms, if it knows any, and its direct conversations. The same in the
/// sidebar and on a phone.
#[component]
pub(crate) fn Conversations() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let channels = Signal::derive(move || {
        live.channels.with(|channels| {
            channels
                .iter()
                .filter(|c| c.role != "DISABLED")
                .map(|c| Peer::Channel { channel: c.index })
                .collect::<Vec<_>>()
        })
    });
    let directs = Signal::derive(move || {
        live.conversations.with(|conversations| {
            conversations
                .iter()
                .map(|c| c.peer)
                .filter(|peer| matches!(peer, Peer::Node { node } if !live.is_room(*node)))
                .collect::<Vec<_>>()
        })
    });
    // Every room the radio knows: those with something said in them first,
    // the latest first, then the rest by name.
    let rooms = Signal::derive(move || {
        let mut rooms: Vec<Peer> = live.conversations.with(|conversations| {
            conversations
                .iter()
                .map(|c| c.peer)
                .filter(|peer| matches!(peer, Peer::Node { node } if live.is_room(*node)))
                .collect()
        });
        let mut quiet: Vec<(String, u32)> = live.nodes.with(|nodes| {
            nodes
                .values()
                // One the radio no longer has, only with something said in it.
                .filter(|n| n.role.as_deref() == Some("ROOM") && n.on_radio != Some(false))
                .filter(|n| !rooms.contains(&Peer::Node { node: n.num }))
                .map(|n| {
                    (
                        n.long_name.clone().unwrap_or_default().to_lowercase(),
                        n.num,
                    )
                })
                .collect()
        });
        quiet.sort();
        rooms.extend(quiet.into_iter().map(|(_, node)| Peer::Node { node }));
        rooms
    });
    view! {
        <Section
            bit=SECTION_CHANNELS
            title=Signal::derive(move || t_string!(i18n, nav_channels).to_owned())
            peers=channels
        />
        <Show when=move || !rooms.with(Vec::is_empty)>
            <Section
                bit=SECTION_ROOMS
                title=Signal::derive(move || t_string!(i18n, nav_rooms).to_owned())
                peers=rooms
            />
        </Show>
        <Section
            bit=SECTION_DIRECTS
            title=Signal::derive(move || t_string!(i18n, nav_directs).to_owned())
            peers=directs
        />
        <Show when=move || {
            directs.with(Vec::is_empty) && !live.preferences.with(|p| p.sections_folded & SECTION_DIRECTS != 0)
        }>
            <p class="empty dim">{t!(i18n, nav_no_directs)}</p>
        </Show>
    }
}

/// The bit each section of the conversations takes in the preferences when
/// it is folded away.
const SECTION_CHANNELS: u8 = 1;
const SECTION_ROOMS: u8 = 2;
const SECTION_DIRECTS: u8 = 4;

/// A section of the conversations, folded away at its heading, as it is
/// kept: folded, what still calls for one stays, the conversations with
/// something unread, each with its count, and the one open, so as not to
/// lose where one is.
#[component]
fn Section(bit: u8, title: Signal<String>, peers: Signal<Vec<Peer>>) -> impl IntoView {
    let live = expect_context::<Live>();
    let folded = move || live.preferences.with(|p| p.sections_folded & bit != 0);
    let fold = move |_| {
        let mut preferences = live.preferences.get_untracked();
        preferences.sections_folded ^= bit;
        live.prefer(preferences);
    };
    let shown = move || {
        let open = (live.page.get() == Page::Chat)
            .then(|| live.open.get())
            .flatten();
        let mut peers = peers.get();
        if folded() {
            live.conversations.with(|c| {
                peers.retain(|peer| {
                    Some(*peer) == open
                        || c.iter()
                            .any(|c| c.peer == *peer && c.unread > 0 && !c.muted)
                });
            });
        }
        peers
    };
    view! {
        <h2 class="folding">
            <button type="button" aria-expanded=move || (!folded()).to_string() on:click=fold>
                <span>{move || title.get()}</span>
                <span class="chevron" class:folded=folded inner_html=CHEVRON></span>
            </button>
        </h2>
        <For each=shown key=|peer| *peer let:peer>
            <PeerItem peer />
        </For>
    }
}

/// A battery, as full as it is, by a fifth: empty, and a bar for each
/// quarter it holds, rounded.
const BATTERIES: [&str; 5] = [
    include_str!("../vendor/tabler-icons-3.51.0/icons/outline/battery-vertical.svg"),
    include_str!("../vendor/tabler-icons-3.51.0/icons/outline/battery-vertical-1.svg"),
    include_str!("../vendor/tabler-icons-3.51.0/icons/outline/battery-vertical-2.svg"),
    include_str!("../vendor/tabler-icons-3.51.0/icons/outline/battery-vertical-3.svg"),
    include_str!("../vendor/tabler-icons-3.51.0/icons/outline/battery-vertical-4.svg"),
];

/// A battery plugged in: on power, whether it charges it or there is none,
/// which neither firmware tells apart.
const PLUGGED: &str =
    include_str!("../vendor/tabler-icons-3.51.0/icons/outline/battery-vertical-charging-2.svg");

/// The icon of a battery so full, in percent.
fn battery_icon(level: u32) -> &'static str {
    BATTERIES[match level {
        0..=12 => 0,
        13..=37 => 1,
        38..=62 => 2,
        63..=87 => 3,
        _ => 4,
    }]
}

/// What a radio's battery shows: how full it is, or that it is on power.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BatteryLook {
    Level(u32),
    Plugged,
}

/// A radio's battery, the selected one's if none is said, while it is
/// connected: its icon by how full it is, and how much, marked when low,
/// while it runs on it; a plug while it is on power, which is said with
/// more than 100: by Meshtastic, whether it charges a battery or has none;
/// by the daemon for MeshCore, which says only its voltage, when that is
/// over a full battery's, as on USB. Or as its user said: always on its
/// battery, full at most, or always on power; and the plug, or anything,
/// only if they want it shown.
#[component]
pub(crate) fn RadioBattery(#[prop(optional)] radio: Option<RadioId>) -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let look = Memo::new(move |_| {
        let id = radio.or_else(|| live.selected.get())?;
        live.radios.with(|radios| {
            let radio = radios.as_ref()?.iter().find(|r| r.id == id)?;
            if radio.link != LinkState::Ready {
                return None;
            }
            let battery = radio.battery;
            let level = radio.battery_level;
            let plugged = match battery.power {
                Power::Auto => level? > 100,
                Power::Battery => false,
                Power::Plugged => true,
            };
            match (battery.shown, plugged) {
                (BatteryShown::Hidden, _) => None,
                (BatteryShown::BatteryOnly, true) => None,
                (BatteryShown::BatteryAndPlug, true) => Some(BatteryLook::Plugged),
                (_, false) => level.map(|level| BatteryLook::Level(level.min(100))),
            }
        })
    });
    move || {
        look.get().map(|look| match look {
            BatteryLook::Level(level) => view! {
                <span
                    class="radio-battery"
                    class:low=level < 20
                    title=move || t_string!(i18n, node_battery)
                >
                    <span class="icon" inner_html=battery_icon(level)></span>
                    {format!("{level} %")}
                </span>
            }
            .into_any(),
            BatteryLook::Plugged => view! {
                <span
                    class="radio-battery plugged"
                    title=move || t_string!(i18n, radio_on_power)
                    aria-label=move || t_string!(i18n, radio_on_power)
                >
                    <span class="icon" inner_html=PLUGGED></span>
                </span>
            }
            .into_any(),
        })
    }
}

/// The selected radio's name, and how it is.
#[component]
fn RadioHead() -> impl IntoView {
    let live = expect_context::<Live>();
    let radio = move || live.selected_radio();
    let link = Signal::derive(move || radio().map_or(LinkState::Connecting, |r| r.link));
    let kind = move || match radio().map(|r| r.kind) {
        Some(RadioKind::Meshtastic) => "Meshtastic",
        Some(RadioKind::Meshcore) => "MeshCore",
        None => "",
    };
    view! {
        <header class="sidebar-head">
            <h1>{move || radio().map(|r| r.name)}</h1>
            // In one line: if it does not fit, the link gives way. How many
            // nodes there are is said by the list below.
            <span class="dim head-facts">
                <span>{kind}</span>
                <span class="link">
                    <LinkLabel link />
                </span>
                <RadioBattery />
            </span>
        </header>
    }
}

/// A channel or a node to talk to.
#[component]
pub(crate) fn PeerItem(peer: Peer) -> impl IntoView {
    let live = expect_context::<Live>();
    let class = move || {
        if live.page.get() == Page::Chat && live.open.get() == Some(peer) {
            "item active"
        } else {
            "item"
        }
    };
    let marker = match peer {
        Peer::Channel { .. } => view! { <span class="mark-channel">"#"</span> }.into_any(),
        Peer::Node { node } => {
            let i18n = use_i18n();
            let hops = move || live.nodes.with(|n| n.get(&node).and_then(|n| n.hops_away));
            // MeshCore's hops are the way the radio keeps to the node, not how
            // far it heard it: what matters is whether it has one, as what is
            // sent floods to find one when it does not.
            let meshcore = move || live.selected_kind() == Some(RadioKind::Meshcore);
            let class = move || match (meshcore(), hops()) {
                (_, Some(0)) => "mark-node direct",
                (true, Some(_)) => "mark-node routed",
                (true, None) => "mark-node no-route",
                (false, Some(1..=2)) => "mark-node near",
                (false, Some(3..=4)) => "mark-node mid",
                (false, _) => "mark-node far",
            };
            let title = move || {
                meshcore().then(|| match hops() {
                    Some(0) => t_string!(i18n, mark_direct).to_owned(),
                    Some(1) => t_string!(i18n, mark_routed_one).to_owned(),
                    Some(hops) => t_string!(i18n, mark_routed).replace("{n}", &hops.to_string()),
                    None => t_string!(i18n, mark_no_route).to_owned(),
                })
            };
            view! { <span class=class title=title></span> }.into_any()
        }
    };
    let label = move || {
        let title = title(live, peer);
        // The sidebar marks channels already.
        title
            .strip_prefix("# ")
            .map_or_else(|| title.clone(), str::to_owned)
    };
    // What others wrote in it not read yet: none while it is read; grey
    // while it is silenced, which then says so.
    let silenced = move || muted(live, peer);
    let unread = move || {
        let read_now = live.open.get() == Some(peer) && live.reading.get();
        let unread = live
            .conversations
            .with(|c| c.iter().find(|c| c.peer == peer).map_or(0, |c| c.unread));
        (!read_now && unread > 0).then(|| {
            view! { <span class="unread" class:quiet=silenced>{unread_count(unread)}</span> }
        })
    };
    view! {
        <button class=class class:muted=silenced on:click=move |_| live.open_chat(peer)>
            {marker}
            <span class="label">{label}</span>
            {unread}
            {move || silenced().then(|| view! { <span class="muted-mark" inner_html=BELL_OFF></span> })}
        </button>
    }
}

/// Whether a conversation of the selected radio is silenced.
pub fn muted(live: Live, peer: Peer) -> bool {
    live.conversations
        .with(|c| c.iter().any(|c| c.peer == peer && c.muted))
}

/// Silences a conversation of the selected radio, or no longer: every
/// client hears of it, this one too.
pub fn toggle_muted(live: Live, peer: Peer) {
    let Some(radio) = live.selected.get_untracked() else {
        return;
    };
    let now = untrack(|| muted(live, peer));
    spawn_local(async move {
        let _ = daemon::set_muted(radio, peer, !now).await;
    });
}

/// A bell crossed beside the open conversation's name, while it is
/// silenced; its button in the heading, or its menu, gives it voice again.
#[component]
fn SilencedMark(peer: Peer) -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    move || {
        muted(live, peer).then(|| {
            view! {
                <span
                    class="mark"
                    title=move || t_string!(i18n, chat_muted)
                    aria-label=move || t_string!(i18n, chat_muted)
                    inner_html=BELL_OFF
                ></span>
            }
        })
    }
}

/// Silences the open conversation, or no longer: lit while it is, with the
/// bell it would ring again.
#[component]
fn MuteButton(peer: Peer) -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let on = move || muted(live, peer);
    let label = move || {
        if on() {
            t_string!(i18n, chat_unmute)
        } else {
            t_string!(i18n, chat_mute)
        }
    };
    view! {
        <button
            class="icon-button spare"
            class:on=on
            aria-pressed=move || on().to_string()
            title=label
            aria-label=label
            inner_html=move || if on() { BELL_ON } else { BELL_OFF }
            on:click=move |_| toggle_muted(live, peer)
        ></button>
    }
}

/// What a node can be marked, among the actions of its page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    /// A favourite of the radio.
    Favorite,
    /// Silent on the radio as it writes to it.
    Muted,
    /// Nothing it sends taken.
    Ignored,
}

impl Mark {
    fn icon(self) -> &'static str {
        match self {
            Mark::Favorite => STAR,
            Mark::Muted => RADIO_MUTED,
            Mark::Ignored => IGNORED,
        }
    }

    /// Whether a node of the selected radio has it. One ignored is silent
    /// by itself, whatever else the radio keeps of it.
    fn on(self, live: Live, node: u32) -> bool {
        live.nodes.with(|nodes| {
            nodes.get(&node).is_some_and(|n| match self {
                Mark::Favorite => n.favorite,
                Mark::Muted => n.muted || n.ignored,
                Mark::Ignored => n.ignored,
            })
        })
    }

    /// Whether another mark keeps it from changing, as on Meshtastic: a
    /// favourite is not ignored, nor one ignored a favourite, nor silenced
    /// or no longer; the mark it has goes first.
    fn held(self, live: Live, node: u32) -> bool {
        live.selected_kind() == Some(RadioKind::Meshtastic)
            && live.nodes.with(|nodes| {
                nodes.get(&node).is_some_and(|n| match self {
                    Mark::Favorite | Mark::Muted => n.ignored,
                    Mark::Ignored => n.favorite,
                })
            })
    }

    /// What is done with it, as it is now.
    fn action(self, live: Live, i18n: I18nContext<Locale>, node: u32) -> &'static str {
        match (self, self.on(live, node)) {
            (Mark::Favorite, true) => t_string!(i18n, node_unfavorite),
            (Mark::Favorite, false) => t_string!(i18n, node_favorite),
            (Mark::Muted, true) => t_string!(i18n, node_unmute),
            (Mark::Muted, false) => t_string!(i18n, node_mute),
            (Mark::Ignored, true) => t_string!(i18n, node_unignore),
            (Mark::Ignored, false) => t_string!(i18n, node_ignore),
        }
    }

    /// Why nothing can be done with it, while another mark holds it.
    fn held_why(self, live: Live, i18n: I18nContext<Locale>, node: u32) -> Option<&'static str> {
        self.held(live, node).then(|| match self {
            Mark::Favorite => t_string!(i18n, node_favorite_held),
            Mark::Muted => t_string!(i18n, node_mute_held),
            Mark::Ignored => t_string!(i18n, node_ignore_held),
        })
    }

    /// What its button says: why nothing can be done, or what is.
    fn label(self, live: Live, i18n: I18nContext<Locale>, node: u32) -> &'static str {
        self.held_why(live, i18n, node)
            .unwrap_or_else(|| self.action(live, i18n, node))
    }

    /// Marks a node of the selected radio, or no longer: every client hears
    /// of it, this one too.
    fn toggle(self, live: Live, node: u32) {
        let Some(radio) = live.selected.get_untracked() else {
            return;
        };
        let now = untrack(|| self.on(live, node));
        spawn_local(async move {
            let _ = match self {
                Mark::Favorite => daemon::set_favorite(radio, node, !now).await,
                Mark::Muted => daemon::set_node_muted(radio, node, !now).await,
                Mark::Ignored => daemon::set_ignored(radio, node, !now).await,
            };
        });
    }
}

/// Marks the node of the page, or no longer: lit while it is, the star
/// filled too; held, while another mark keeps it as it is.
#[component]
fn MarkButton(node: u32, mark: Mark) -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let on = move || mark.on(live, node);
    let label = move || mark.label(live, i18n, node);
    view! {
        <button
            class="icon-button spare"
            class:favorite=mark == Mark::Favorite
            class:on=on
            aria-pressed=move || on().to_string()
            disabled=move || mark.held(live, node)
            title=label
            aria-label=label
            inner_html=mark.icon()
            on:click=move |_| mark.toggle(live, node)
        ></button>
    }
}

/// How many unread, as a count shows it: past 99, 99+.
pub fn unread_count(unread: u32) -> String {
    if unread > 99 {
        "99+".to_owned()
    } else {
        unread.to_string()
    }
}

/// The selected radio's own node, and the way to its settings.
#[component]
pub(crate) fn LocalFoot() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let local = move || live.status.get().and_then(|s| s.local);
    let num = move || local().map(|l| l.num);
    let name = move || {
        let num = num()?;
        live.nodes.with(|nodes| nodes.get(&num)?.long_name.clone())
    };
    // Its node's short name, or, with none known yet, what its button on the
    // rail shows.
    let short = move || {
        num()
            .map(|num| short_name(live, num))
            .filter(|short| !short.is_empty())
            .or_else(|| {
                live.selected_radio()
                    .map(|r| r.short_name.unwrap_or_else(|| badge::initials(&r.name)))
            })
            .unwrap_or_default()
    };
    let detail = move || {
        local().map(|l| match l.hw_model.as_deref().map(model) {
            Some(hw) => format!("{} · {hw}", l.id),
            None => l.id,
        })
    };
    let class = move || {
        if live.page.get() == Page::RadioSettings {
            "settings active"
        } else {
            "settings"
        }
    };
    // In the radio's own colour, if it was given one, as its button on the
    // rail is when selected.
    let badge = move || live.selected_radio().map(|r| r.badge).unwrap_or_default();
    let avatar_class = move || {
        if badge().color.is_some() {
            "avatar colored"
        } else {
            "avatar"
        }
    };
    // Its own page, by its avatar and its name, once its node is known.
    let open_own = move |_| {
        if let Some(num) = num() {
            live.open_node(num);
        }
    };
    let own_open = move || {
        live.page.get() == Page::Node && live.node.get().is_some() && live.node.get() == num()
    };
    view! {
        <footer class="local-foot">
            <button
                class="own-node"
                class:active=own_open
                disabled=move || num().is_none()
                title=move || t_string!(i18n, nav_own_node)
                on:click=open_own
            >
                <span class=avatar_class style=move || badge::style(&badge())>
                    {short}
                </span>
                <span class="who">
                    <b title=name>
                        {move || name().unwrap_or_else(|| t_string!(i18n, nav_my_node).to_owned())}
                    </b>
                    <span class="mono dim">{detail}</span>
                </span>
            </button>
            <button
                class=class
                title=move || t_string!(i18n, nav_radio_settings)
                aria-label=move || t_string!(i18n, nav_radio_settings)
                on:click=move |_| live.go(Page::RadioSettings)
            >
                <svg viewBox="0 0 24 24" aria-hidden="true">
                    <path d="M4 6h10M18 6h2M4 12h4M12 12h8M4 18h12"></path>
                    <circle cx="16" cy="6" r="2"></circle>
                    <circle cx="10" cy="12" r="2"></circle>
                    <circle cx="18" cy="18" r="2"></circle>
                </svg>
            </button>
        </footer>
    }
}

/// Over the page: what is showing, and what can be done with it.
#[component]
fn Topbar() -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let heading = move || match live.page.get() {
        // A tab's own page, on a phone, says the radio instead of its name,
        // which the bar of tabs says.
        Page::Nodes => view! {
            <h1 class="page-title">{t!(i18n, nodes_title)}</h1>
            <crate::links::AddNodeLink />
        }
        .into_any(),
        Page::Map => match live.map_pick.get() {
            // On a phone the node's card says it all, under the radio.
            Some(node) => view! {
                <div class="wide-only">
                    <PeerHeading peer=Peer::Node { node } />
                </div>
            }
            .into_any(),
            None => view! { <h1 class="page-title">{t!(i18n, page_map)}</h1> }.into_any(),
        },
        Page::Packets => view! {
            <h1 class="page-title">{t!(i18n, page_packets)}</h1>
            <div class="actions">
                <crate::packets::PauseButton />
            </div>
        }
        .into_any(),
        Page::Search => view! { <h1>{t!(i18n, search_title)}</h1> }.into_any(),
        // On a phone: the way to the radio's channels, to edit them.
        Page::Chats => view! {
            <h1 class="page-title">{t!(i18n, page_chats)}</h1>
            <div class="actions">
                <button
                    class="icon-button"
                    title=move || t_string!(i18n, chats_edit_channels)
                    aria-label=move || t_string!(i18n, chats_edit_channels)
                    inner_html=GEAR
                    on:click=move |_| live.go(Page::Channels)
                ></button>
            </div>
        }
        .into_any(),
        Page::More => view! { <h1 class="page-title">{t!(i18n, page_more)}</h1> }.into_any(),
        Page::Node => match live.node.get() {
            Some(node) => view! { <PeerHeading peer=Peer::Node { node } /> }.into_any(),
            None => ().into_any(),
        },
        Page::RadioSettings => view! {
            <h1>{t!(i18n, nav_radio_settings)}</h1>
        }
        .into_any(),
        Page::Channels => view! { <h1>{t!(i18n, settings_tab_channels)}</h1> }.into_any(),
        // Back to their menu from one of its screens, and from it to its
        // page, whose node it is, and said by its name.
        Page::NodeSettings => match live.node.get() {
            Some(node) => view! {
                <button
                    class="icon-button back"
                    title=move || {
                        if live.node_screen.get().is_some() {
                            t_string!(i18n, admin_menu)
                        } else {
                            t_string!(i18n, node_page)
                        }
                    }
                    aria-label=move || {
                        if live.node_screen.get().is_some() {
                            t_string!(i18n, admin_menu)
                        } else {
                            t_string!(i18n, node_page)
                        }
                    }
                    on:click=move |_| {
                        if live.node_screen.get_untracked().is_some() {
                            live.close_node_screen();
                        } else {
                            live.go(Page::Node);
                        }
                    }
                >
                    <svg viewBox="0 0 24 24" aria-hidden="true">
                        <path d="M5 12h14M5 12l6 6M5 12l6 -6"></path>
                    </svg>
                </button>
                <div class="heading">
                    <h1>
                        <span class="title-text">
                            {move || crate::chat::title(live, Peer::Node { node })}
                        </span>
                    </h1>
                    <span class="dim">{t!(i18n, admin_title)}</span>
                </div>
            }
            .into_any(),
            None => ().into_any(),
        },
        Page::Preferences => view! {
            <div class="heading">
                <h1>{t!(i18n, prefs_title)}</h1>
                <span class="dim">{t!(i18n, prefs_text)}</span>
            </div>
        }
        .into_any(),
        Page::Notifications => view! {
            <div class="heading">
                <h1>{t!(i18n, notifications_title)}</h1>
                <span class="dim">{t!(i18n, notifications_text)}</span>
            </div>
        }
        .into_any(),
        Page::MapSettings => view! {
            <div class="heading">
                <h1>{t!(i18n, map_settings_title)}</h1>
                <span class="dim">{t!(i18n, map_settings_text)}</span>
            </div>
        }
        .into_any(),
        Page::Data => view! {
            <div class="heading">
                <h1>{t!(i18n, data_title)}</h1>
                <span class="dim">{t!(i18n, data_text)}</span>
            </div>
        }
        .into_any(),
        Page::AutoReplies => view! {
            <div class="heading">
                <h1>{t!(i18n, replies_title)}</h1>
                <span class="dim">{t!(i18n, replies_text)}</span>
            </div>
            <div class="actions">
                <button
                    class="primary with-icon"
                    title=move || t_string!(i18n, reply_add_title)
                    on:click=move |_| {
                        live.reply_editing.set(crate::auto_replies::ReplyEditing::Adding(false));
                    }
                >
                    <span class="icon" inner_html=PLUS></span>
                    <span class="label">{t!(i18n, replies_add)}</span>
                </button>
            </div>
        }
        .into_any(),
        Page::Radios => {
            let count = move || live.radios.with(|r| r.as_ref().map_or(0, Vec::len));
            view! {
                <div class="heading">
                    <h1>{t!(i18n, radios_title)}</h1>
                    <span class="dim">
                        <span class="wide-only">{move || t!(i18n, radios_count, count = count())}</span>
                        <span class="phone-only">{move || t!(i18n, radios_count_phone, count = count())}</span>
                    </span>
                </div>
                <div class="actions">
                    <button
                        class="primary with-icon"
                        title=move || t_string!(i18n, radio_add_title)
                        on:click=move |_| live.radio_editing.set(Editing::Adding)
                    >
                        <span class="icon" inner_html=PLUS></span>
                        <span class="label">{t!(i18n, radio_add_title)}</span>
                    </button>
                </div>
            }
            .into_any()
        }
        Page::Chat => match live.open.get() {
            Some(peer) => view! { <PeerHeading peer /> }.into_any(),
            None => view! { <h1>{t!(i18n, page_chat)}</h1> }.into_any(),
        },
    };
    view! {
        <header class="topbar">
            <button
                class="menu-toggle"
                aria-label=move || t_string!(i18n, nav_menu)
                on:click=move |_| live.menu.update(|open| *open = !*open)
            >
                <svg viewBox="0 0 24 24" aria-hidden="true">
                    <path d="M4 6h16M4 12h16M4 18h16"></path>
                </svg>
            </button>
            <crate::phone::PhoneBack />
            {move || crate::phone::is_tab(live.page.get()).then(|| view! { <crate::phone::RadioChip /> })}
            {heading}
        </header>
    }
}

/// The open conversation's heading, and what can be done with whom it is with.
#[component]
fn PeerHeading(peer: Peer) -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    match peer {
        Peer::Channel { channel } => {
            // A MeshCore channel's region: said under its name, beside its
            // slot, and picked in its button for good.
            let regions = crate::meshcore_regions::ChannelRegions::of(channel);
            let meshcore = move || live.selected_kind() == Some(RadioKind::Meshcore);
            view! {
                <div class="heading">
                    <h1>
                        <span class="title-text">{move || title(live, peer)}</span>
                        <SilencedMark peer />
                    </h1>
                    <span class="dim">
                        {t!(i18n, nav_channel_slot, index = channel)}
                        {move || meshcore().then(|| view! {
                            " · "
                            <crate::meshcore_regions::RegionWords regions />
                        })}
                    </span>
                </div>
                <div class="actions">
                    {move || {
                        meshcore()
                            .then(|| view! { <crate::meshcore_regions::ChannelRegion channel regions /> })
                    }}
                    <button
                        class="icon-button spare"
                        title=move || forget_label(live, i18n, peer)
                        aria-label=move || forget_label(live, i18n, peer)
                        inner_html=TRASH
                        on:click=move |_| forget_conversation(live, i18n, peer)
                    ></button>
                    <MuteButton peer />
                    <HeadingMore can_history=false can_remove=false mute=peer />
                </div>
            }
            .into_any()
        }
        Peer::Node { node } => {
            let known = move || live.nodes.with(|nodes| nodes.get(&node).cloned());
            let local = move || {
                live.status
                    .with(|s| s.as_ref()?.local.as_ref().map(|l| l.num))
                    == Some(node)
            };
            // On its page, what it is: how it is doing is in the page below.
            // Elsewhere, how it is reached and when it was last heard.
            let detail = move || {
                let known = known()?;
                let mut parts: Vec<AnyView> = vec![known.id.clone().into_any()];
                if live.page.get() == Page::Node {
                    // Its role by name; its code beside, where there is room,
                    // but MeshCore's, whose kinds are named alone.
                    let meshcore = live.selected_kind() == Some(RadioKind::Meshcore);
                    if let Some(role) = known.role.clone() {
                        let name = crate::names::role_name(i18n.get_locale(), &role);
                        parts.push(if meshcore {
                            name.into_any()
                        } else {
                            view! {
                                {name}
                                <span class="code">" (" {role} ")"</span>
                            }
                            .into_any()
                        });
                    }
                    if let Some(hardware) = known.hw_model.as_deref().filter(|h| !h.is_empty()) {
                        parts.push(model(hardware).into_any());
                    }
                } else {
                    if let Some(reach) = reach_words(i18n, &known, local()) {
                        parts.push(reach.into_any());
                    }
                    if live.page.get() == Page::Chat && live.is_room(node) {
                        // First, as what matters most in a room, and what a
                        // phone has room for.
                        parts.insert(0, view! { <crate::rooms::AccessWords node /> }.into_any());
                    }
                    if let Some(heard) = known.last_heard {
                        parts.push(ago(live.now.get(), heard).into_any());
                    }
                }
                let mut joined = Vec::with_capacity(parts.len() * 2);
                for (index, part) in parts.into_iter().enumerate() {
                    if index > 0 {
                        joined.push(" · ".into_any());
                    }
                    joined.push(part);
                }
                Some(joined.collect_view())
            };
            let class = move || {
                if badge::is_emoji(&short_name(live, node)) {
                    "node-avatar emoji"
                } else {
                    "node-avatar"
                }
            };
            let avatar_style = move || avatar_style(live, node, &node_name(live, node));
            let favorite = move || known().is_some_and(|n| n.favorite);
            let unmessagable = move || known().is_some_and(|n| n.unmessagable);
            // Not in the radio's list: meshctl alone keeps it, and the radio
            // does nothing asked of it but take it back.
            let gone = move || known().is_some_and(|n| n.on_radio == Some(false));
            // A favourite of the radio's, or not: chosen on its page, for any
            // node but its own; on a MeshCore radio, a contact it has, as the
            // mark is kept with the contact. On a Meshtastic one, of a node
            // it does not have, only taken off: the firmware takes none.
            let can_favor = move || {
                !local()
                    && match live.selected_kind() {
                        Some(RadioKind::Meshtastic) => known().is_some() && (!gone() || favorite()),
                        Some(RadioKind::Meshcore) => {
                            known().is_some_and(|n| n.on_radio == Some(true))
                        }
                        _ => false,
                    }
            };
            // Beside the name, what it is, as the list shows it: marks, not
            // buttons, which are with the rest of what is done with it.
            let star = move || {
                favorite().then(|| {
                    view! {
                        <span
                            class="mark star"
                            title=move || t_string!(i18n, node_favorite_mark)
                            aria-label=move || t_string!(i18n, node_favorite_mark)
                            inner_html=STAR
                        ></span>
                    }
                })
            };
            // Nobody reads what is sent to it, it tells: marked, and its chat
            // is not the first thing offered.
            let muted = move || {
                unmessagable().then(|| {
                    view! {
                        <span
                            class="mark muted"
                            title=move || t_string!(i18n, node_unmessagable)
                            aria-label=move || t_string!(i18n, node_unmessagable)
                            inner_html=MESSAGE_OFF
                        ></span>
                    }
                })
            };
            // Kept by meshctl alone, the last, as the list has it.
            let kept = move || {
                gone().then(|| {
                    view! {
                        <span
                            class="mark kept"
                            title=move || t_string!(i18n, node_kept)
                            aria-label=move || t_string!(i18n, node_kept)
                            inner_html=DATABASE
                        ></span>
                    }
                })
            };
            // Silent on the radio, or ignored, which is silent by itself: marked,
            // as the list does.
            let marks = move || {
                let (ignored, radio_muted) =
                    known().map_or((false, false), |n| (n.ignored, n.muted && !n.ignored));
                view! {
                    {radio_muted
                        .then(|| {
                            view! {
                                <span
                                    class="mark"
                                    title=move || t_string!(i18n, node_muted)
                                    aria-label=move || t_string!(i18n, node_muted)
                                    inner_html=RADIO_MUTED
                                ></span>
                            }
                        })}
                    {ignored
                        .then(|| {
                            view! {
                                <span
                                    class="mark ignored"
                                    title=move || ignored_words(live, i18n)
                                    aria-label=move || ignored_words(live, i18n)
                                    inner_html=IGNORED
                                ></span>
                            }
                        })}
                }
            };
            // Where else there is to go with the node: from the chat, its page;
            // from its page, the chat. On the map its card has both already.
            // What says which actions there are, and no more: drawn again only
            // as one of them changes, not as the node is heard anew, which it
            // is all the while, and would close its menu under the finger.
            let shape = Memo::new(move |_| {
                let kind = live.selected_kind();
                // Written to only once the radio has it again: a MeshCore
                // radio finds no contact to write to, a Meshtastic one no
                // key to seal it with.
                let unkept = gone();
                // Silenced, on a Meshtastic radio, only one it has: the
                // firmware does nothing of one it does not. Let go of
                // still, here.
                let mutable = !gone() || known().is_some_and(|n| n.muted);
                // A MeshCore repeater, room or sensor, administered by its
                // console; a Meshtastic node by its admin keys.
                let administered = match kind {
                    Some(RadioKind::Meshcore) => known().is_some_and(|n| {
                        matches!(n.role.as_deref(), Some("REPEATER" | "ROOM" | "SENSOR"))
                    }),
                    _ => true,
                };
                (
                    live.page.get(),
                    local(),
                    unkept,
                    unmessagable(),
                    live.talks(node),
                    kind,
                    administered,
                    can_favor(),
                    mutable,
                )
            });
            let action = move || {
                let (
                    page,
                    local,
                    unkept,
                    unmessagable,
                    talks,
                    kind,
                    administered,
                    favorable,
                    mutable,
                ) = shape.get();
                // Its own node takes no messages from it: its settings instead.
                let settings = (page == Page::Node && local).then(|| {
                    view! {
                        <button
                            class="with-icon"
                            title=move || t_string!(i18n, nav_radio_settings)
                            on:click=move |_| live.go(Page::RadioSettings)
                        >
                            <span class="icon" inner_html=GEAR></span>
                            <span class="label">{t!(i18n, own_settings)}</span>
                        </button>
                    }
                });
                let chat = (page == Page::Node && !local && !unkept && talks).then(|| {
                    if unmessagable {
                        view! {
                            <button
                                class="with-icon"
                                title=move || t_string!(i18n, node_unmessagable)
                                on:click=move |_| live.open_chat(peer)
                            >
                                <span class="icon" inner_html=MESSAGE_OFF></span>
                                <span class="label">{t!(i18n, node_message)}</span>
                            </button>
                        }
                        .into_any()
                    } else {
                        view! {
                            <button
                                class="primary with-icon"
                                title=move || t_string!(i18n, node_message)
                                on:click=move |_| live.open_chat(peer)
                            >
                                <span class="icon" inner_html=MESSAGE></span>
                                <span class="label">{t!(i18n, node_message)}</span>
                            </button>
                        }
                        .into_any()
                    }
                });
                let profile = (page == Page::Chat).then(|| {
                    view! {
                        <button on:click=move |_| live.open_node(node)>{t!(i18n, node_page)}</button>
                    }
                });
                // What it was asked for, on its page: in a drawer.
                // Forgetting it: in a drawer, which says how much.
                let remove = (page == Page::Node && !local).then(|| {
                    view! {
                        <button
                            class="icon-button spare"
                            title=move || t_string!(i18n, remove_title)
                            aria-label=move || t_string!(i18n, remove_title)
                            inner_html=TRASH
                            on:click=move |_| live.removing.set(true)
                        ></button>
                    }
                });
                let history = (page == Page::Node && !local).then(|| {
                    view! {
                        <button
                            class="icon-button spare"
                            title=move || t_string!(i18n, requests_title)
                            aria-label=move || t_string!(i18n, requests_title)
                            on:click=move |_| live.history.set(true)
                        >
                            <svg viewBox="0 0 24 24" aria-hidden="true">
                                <path d="M12 8v4l2 2"></path>
                                <path d="M3.05 11a9 9 0 1 1 .5 4m-.5 5v-5h5"></path>
                            </svg>
                        </button>
                    }
                });
                // What its page shows, as a file to keep.
                let export = (page == Page::Node).then(|| {
                    view! {
                        <button
                            class="icon-button spare"
                            title=move || t_string!(i18n, node_export)
                            aria-label=move || t_string!(i18n, node_export)
                            inner_html=DOWNLOAD
                            on:click=move |_| export_node(live, node)
                        ></button>
                    }
                });
                // A route given by hand, traced: from a MeshCore radio's
                // own page.
                let can_try = page == Page::Node && local && kind == Some(RadioKind::Meshcore);
                let try_route = can_try.then(|| {
                    view! {
                        <button
                            class="icon-button spare"
                            title=move || t_string!(i18n, route_try_title)
                            aria-label=move || t_string!(i18n, route_try_title)
                            inner_html=ROUTE
                            on:click=move |_| live.trying_route.set(true)
                        ></button>
                    }
                });
                // Another node's settings, as its admin.
                let can_admin = page == Page::Node && !local && administered;
                // A MeshCore one only once logged in to as its admin: its
                // screens take nothing less.
                // Neither one the radio does not have: no key to seal it
                // with, no contact to log in to.
                let may_admin = move || {
                    !unkept
                        && (kind != Some(RadioKind::Meshcore)
                            || live.node_admin.get()
                                == live.selected.get().map(|radio| (radio, node)))
                };
                let admin_words = move || {
                    if unkept {
                        t_string!(i18n, node_needs_radio)
                    } else if may_admin() {
                        t_string!(i18n, admin_title)
                    } else {
                        t_string!(i18n, admin_needs_login)
                    }
                };
                let admin = can_admin.then(|| {
                    view! {
                        <button
                            class="icon-button spare"
                            title=admin_words
                            aria-label=admin_words
                            disabled=move || !may_admin()
                            inner_html=GEAR
                            on:click=move |_| live.go(Page::NodeSettings)
                        ></button>
                    }
                });
                // Ignoring it, on its page, of any radio; silencing the radio
                // for it, of a Meshtastic one, the only that can.
                let can_ignore = page == Page::Node && !local;
                let can_favor = page == Page::Node && favorable;
                let star = can_favor.then(|| view! { <MarkButton node mark=Mark::Favorite /> });
                let ignore = can_ignore.then(|| view! { <MarkButton node mark=Mark::Ignored /> });
                let can_mute_node = can_ignore && kind == Some(RadioKind::Meshtastic) && mutable;
                let mute_node =
                    can_mute_node.then(|| view! { <MarkButton node mark=Mark::Muted /> });
                // Silencing its conversation, from it; and forgetting it.
                let mute = (page == Page::Chat).then(|| view! { <MuteButton peer /> });
                let forget = (page == Page::Chat).then(|| {
                    let label = move || forget_label(live, i18n, peer);
                    view! {
                        <button
                            class="icon-button spare"
                            title=label
                            aria-label=label
                            inner_html=TRASH
                            on:click=move |_| forget_conversation(live, i18n, peer)
                        ></button>
                    }
                });
                // Where there is no room for them, those in a menu.
                let can_remove = remove.is_some();
                let can_history = history.is_some();
                let can_export = export.is_some().then_some(node);
                let muting = (page == Page::Chat).then_some(peer);
                let more = (can_remove
                    || can_history
                    || can_export.is_some()
                    || can_try
                    || muting.is_some())
                .then(|| match muting {
                    Some(mute) => view! { <HeadingMore can_history can_remove mute /> }.into_any(),
                    None => {
                        let favor = can_favor.then_some(node);
                        let ignore = can_ignore.then_some(node);
                        let mute_node = can_mute_node.then_some(node);
                        view! {
                            <HeadingMore
                                can_history
                                can_remove
                                can_admin
                                may_admin=Signal::derive(may_admin)
                                export=can_export
                                can_try
                                favor
                                ignore
                                mute_node
                            />
                        }
                        .into_any()
                    }
                });
                // The three dots last, against the edge, as menus go.
                view! {
                    {remove}
                    {star}
                    {mute_node}
                    {ignore}
                    {history}
                    {export}
                    {try_route}
                    {admin}
                    {forget}
                    {mute}
                    {profile}
                    {settings}
                    {chat}
                    {more}
                }
            };
            // Back to where its page was opened from, on its page.
            let back = move || {
                (live.page.get() == Page::Node).then(|| {
                    let label = move || {
                        let to = live
                            .back
                            .with(|back| back.last().copied())
                            .unwrap_or(Back::Page(Page::Nodes));
                        match to {
                            Back::Node(other) => t_string!(i18n, back_node)
                                .replace("{name}", &title(live, Peer::Node { node: other })),
                            Back::Page(Page::Map) => t_string!(i18n, back_map).to_owned(),
                            Back::Page(Page::Chat) => t_string!(i18n, back_chat).to_owned(),
                            Back::Page(Page::Packets) => t_string!(i18n, back_packets).to_owned(),
                            Back::Page(_) => t_string!(i18n, back_nodes).to_owned(),
                        }
                    };
                    view! {
                        <button
                            class="icon-button back"
                            title=label
                            aria-label=label
                            on:click=move |_| live.go_back()
                        >
                            <svg viewBox="0 0 24 24" aria-hidden="true">
                                <path d="M5 12h14M5 12l6 6M5 12l6 -6"></path>
                            </svg>
                        </button>
                    }
                })
            };
            view! {
                {back}
                <span class=class style=avatar_style>{move || badge::fit(&short_name(live, node))}</span>
                <div class="heading">
                    <h1>
                        <span class="title-text">{move || title(live, peer)}</span>
                        {star}
                        {marks}
                        {muted}
                        {kept}
                        {move || (live.page.get() == Page::Chat).then(|| view! { <SilencedMark peer /> })}
                    </h1>
                    <span class="dim">{detail}</span>
                </div>
                <div class="actions">
                    {move || (live.page.get() == Page::Chat && live.is_room(node))
                        .then(|| view! {
                            <crate::rooms::ForgetPassword node />
                            <crate::rooms::LogInAgain node />
                        })}
                    {action}
                </div>
            }
            .into_any()
        }
    }
}

/// Forgetting a conversation, in words: a channel is emptied, staying on
/// the radio; a conversation with a node goes.
fn forget_label(
    live: Live,
    i18n: leptos_i18n::I18nContext<crate::i18n::Locale>,
    peer: Peer,
) -> &'static str {
    match peer {
        Peer::Channel { .. } => t_string!(i18n, chat_forget_channel),
        // A room stays among the radio's, emptied.
        Peer::Node { node } if live.is_room(node) => t_string!(i18n, chat_forget_room),
        Peer::Node { .. } => t_string!(i18n, chat_forget_node),
    }
}

/// Forgets a conversation's messages in meshctl, once confirmed: they are
/// gone from what meshctl keeps, not from the mesh.
fn forget_conversation(
    live: Live,
    i18n: leptos_i18n::I18nContext<crate::i18n::Locale>,
    peer: Peer,
) {
    let Some(radio) = live.selected.get_untracked() else {
        return;
    };
    let asked = match peer {
        Peer::Channel { .. } => t_string!(i18n, chat_forget_channel_confirm),
        Peer::Node { node } if live.is_room(node) => t_string!(i18n, chat_forget_room_confirm),
        Peer::Node { .. } => t_string!(i18n, chat_forget_node_confirm),
    };
    let sure = web_sys::window()
        .and_then(|w| w.confirm_with_message(asked).ok())
        .unwrap_or(false);
    if sure {
        spawn_local(async move {
            let _ = crate::daemon::forget_conversation(radio, peer).await;
        });
    }
}

/// The class for a radio's link.
pub fn link_class(link: LinkState) -> &'static str {
    match link {
        LinkState::Ready => "ready",
        LinkState::Syncing => "syncing",
        LinkState::Connecting => "connecting",
        LinkState::Disconnected => "radio-down",
        LinkState::Disabled => "disabled",
    }
}

/// A node's page's lesser actions, where the heading has no room for them
/// as icons: behind three dots, each by its icon and its words. Closed by
/// a click anywhere else, or by choosing.
#[component]
fn HeadingMore(
    can_history: bool,
    can_remove: bool,
    /// Whether the node's settings can be read from it, as its admin.
    #[prop(optional)]
    can_admin: bool,
    /// Whether it may be administered now, as a MeshCore node only once
    /// logged in to as its admin.
    #[prop(optional, into)]
    may_admin: Option<Signal<bool>>,
    /// The conversation to silence from it, if any.
    #[prop(optional)]
    mute: Option<Peer>,
    /// The node whose page to export from it, if any.
    #[prop(default = None)]
    export: Option<u32>,
    /// Whether a route given by hand can be traced from it: on a MeshCore
    /// radio's own page.
    #[prop(optional)]
    can_try: bool,
    /// The node to mark a favourite from it, or no longer, if any.
    #[prop(default = None)]
    favor: Option<u32>,
    /// The node to ignore from it, or no longer, if any.
    #[prop(default = None)]
    ignore: Option<u32>,
    /// The node to have the radio silent for from it, or no longer, if any.
    #[prop(default = None)]
    mute_node: Option<u32>,
) -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    let open = RwSignal::new(false);
    let closing = window_event_listener(leptos::ev::click, move |_| open.set(false));
    on_cleanup(move || closing.remove());
    let choose = move |what: RwSignal<bool>| {
        move |_| {
            open.set(false);
            what.set(true);
        }
    };
    view! {
        <span class="more-actions">
            <button
                class="icon-button"
                class:on=move || open.get()
                aria-haspopup="menu"
                aria-expanded=move || open.get().to_string()
                title=move || t_string!(i18n, heading_more)
                aria-label=move || t_string!(i18n, heading_more)
                inner_html=DOTS_VERTICAL
                on:click=move |ev| {
                    ev.stop_propagation();
                    open.update(|o| *o = !*o);
                }
            ></button>
            <Show when=move || open.get()>
                <div class="heading-menu" role="menu" on:click=|ev| ev.stop_propagation()>
                    {mute
                        .map(|peer| {
                            view! {
                                <button
                                    role="menuitem"
                                    on:click=move |_| {
                                        open.set(false);
                                        toggle_muted(live, peer);
                                    }
                                >
                                    <span
                                        class="icon"
                                        inner_html=move || {
                                            if muted(live, peer) { BELL_ON } else { BELL_OFF }
                                        }
                                    ></span>
                                    {move || {
                                        if muted(live, peer) {
                                            t_string!(i18n, chat_unmute)
                                        } else {
                                            t_string!(i18n, chat_mute)
                                        }
                                    }}
                                </button>
                            }
                        })}
                    {mute
                        .map(|peer| {
                            view! {
                                <button
                                    role="menuitem"
                                    class="danger-item"
                                    on:click=move |_| {
                                        open.set(false);
                                        forget_conversation(live, i18n, peer);
                                    }
                                >
                                    <span class="icon" inner_html=TRASH></span>
                                    {move || forget_label(live, i18n, peer)}
                                </button>
                            }
                        })}
                    {[(favor, Mark::Favorite), (mute_node, Mark::Muted), (ignore, Mark::Ignored)]
                        .into_iter()
                        .filter_map(|(node, mark)| node.map(|node| (node, mark)))
                        .map(|(node, mark)| {
                            view! {
                                // Why it is held, in its tooltip: the menu
                                // would grow too wide to show it.
                                <button
                                    role="menuitem"
                                    disabled=move || mark.held(live, node)
                                    title=move || mark.held_why(live, i18n, node)
                                    on:click=move |_| {
                                        open.set(false);
                                        mark.toggle(live, node);
                                    }
                                >
                                    <span
                                        class="icon"
                                        class:star-on=move || mark == Mark::Favorite && mark.on(live, node)
                                        inner_html=mark.icon()
                                    ></span>
                                    {move || mark.action(live, i18n, node)}
                                </button>
                            }
                        })
                        .collect_view()}
                    {can_admin
                        .then(|| {
                            view! {
                                <button
                                    role="menuitem"
                                    disabled=move || !may_admin.is_none_or(|m| m.get())
                                    // Why it is off, said aside: its words stay
                                    // the menu's own.
                                    title=move || {
                                        (!may_admin.is_none_or(|m| m.get()))
                                            .then(|| t_string!(i18n, admin_needs_login))
                                    }
                                    on:click=move |_| {
                                        open.set(false);
                                        live.go(Page::NodeSettings);
                                    }
                                >
                                    <span class="icon" inner_html=GEAR></span>
                                    {t!(i18n, admin_title)}
                                </button>
                            }
                        })}
                    {export
                        .map(|node| {
                            view! {
                                <button role="menuitem" on:click=move |_| {
                                    open.set(false);
                                    export_node(live, node);
                                }>
                                    <span class="icon" inner_html=DOWNLOAD></span>
                                    {t!(i18n, node_export)}
                                </button>
                            }
                        })}
                    {can_try
                        .then(|| {
                            view! {
                                <button role="menuitem" on:click=choose(live.trying_route)>
                                    <span class="icon" inner_html=ROUTE></span>
                                    {t!(i18n, route_try_title)}
                                </button>
                            }
                        })}
                    {can_history
                        .then(|| {
                            view! {
                                <button role="menuitem" on:click=choose(live.history)>
                                    <span class="icon" inner_html=HISTORY></span>
                                    {t!(i18n, requests_title)}
                                </button>
                            }
                        })}
                    {can_remove
                        .then(|| {
                            view! {
                                <button role="menuitem" class="danger-item" on:click=choose(live.removing)>
                                    <span class="icon" inner_html=TRASH></span>
                                    {t!(i18n, remove_title)}
                                </button>
                            }
                        })}
                </div>
            </Show>
        </span>
    }
}

/// Saves what a node's page shows as a ZIP, over the while its charts
/// show, where the person picks if the app asks; what went wrong, said as
/// a request's problem is.
fn export_node(live: Live, node: u32) {
    let Some(radio) = live.selected.get_untracked() else {
        return;
    };
    let window = live
        .preferences
        .get_untracked()
        .telemetry_window
        .unwrap_or(24 * 3600);
    // Its README in the interface's language, and the window asking where,
    // where one asks.
    let locale = live.locale();
    let lang = crate::language::info(locale).code;
    let title = td_string!(locale, node_export).to_owned();
    spawn_local(async move {
        let saved = match daemon::export_node(radio, node, window, lang).await {
            Ok((name, bytes)) => crate::save::save(&name, "application/zip", &title, &bytes).await,
            Err(failure) => Err(failure),
        };
        if let Err(failure) = saved {
            live.ask_error.set(Some(failure));
        }
    });
}

/// A radio's link, in words.
#[component]
pub fn LinkLabel(#[prop(into)] link: Signal<LinkState>) -> impl IntoView {
    let i18n = use_i18n();
    let live = expect_context::<Live>();
    move || match link.get() {
        LinkState::Disabled => t!(i18n, link_disabled).into_any(),
        _ if live.daemon.get() != Daemon::Connected => t!(i18n, link_daemon_down).into_any(),
        LinkState::Ready => t!(i18n, link_ready).into_any(),
        LinkState::Syncing => t!(i18n, link_syncing).into_any(),
        LinkState::Connecting => t!(i18n, link_connecting).into_any(),
        LinkState::Disconnected => t!(i18n, link_radio_down).into_any(),
    }
}

/// Whether a request was not sent as the login it went first with failed:
/// the node did not answer it, or said no.
fn login_failure(failure: &Failure) -> bool {
    matches!(
        failure,
        Failure::Rejected(
            meshctl_api::ErrorCode::RadioDidNotAnswer
                | meshctl_api::ErrorCode::WrongPassword
                | meshctl_api::ErrorCode::RadioRefused
                | meshctl_api::ErrorCode::NotOnRadio
        )
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_battery_shows_as_full_as_it_is() {
        let bars = |level| {
            BATTERIES
                .iter()
                .position(|&icon| icon == battery_icon(level))
        };
        assert_eq!(bars(0), Some(0));
        assert_eq!(bars(12), Some(0));
        assert_eq!(bars(13), Some(1));
        assert_eq!(bars(50), Some(2));
        assert_eq!(bars(87), Some(3));
        assert_eq!(bars(88), Some(4));
        assert_eq!(bars(100), Some(4));
    }
}
