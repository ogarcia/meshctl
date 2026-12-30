// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! What meshctl keeps between runs, in SQLite: the radios, and what each one
//! last knew of itself and of the mesh.

use crate::channels::{Chat, Fingerprint, Slot, assign, provisional};
use anyhow::{Context, Result};
use meshctl_api::link::LinkParams;
use meshctl_api::{
    BROADCAST, Badge, BatterySettings, Conversation, MapView, Message, MessageHit, MessageId,
    MessageStatus, PacketFilter, PacketKind, PacketReach, Peer, Preferences, RadioId, RadioKind,
    RadioSettings, SearchOrder, SightingId,
};
use meshctl_core::mesh::{
    AckWay, ContactPath, Heard, LocalNode, Node, Position, PositionSource, User,
};
use sqlx::SqliteConnection;
use sqlx::sqlite::{
    SqliteAutoVacuum, SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions,
    SqliteSynchronous,
};
use sqlx::{ConnectOptions, Connection};
use std::collections::HashMap;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

mod auto_replies;
mod backups;
mod coverage;
pub use auto_replies::Keeping;
pub use coverage::Edges as CoverageEdges;
mod link_previews;
pub use link_previews::Kept as KeptPreview;
mod meshcore_packets;
mod radio_log;
pub use meshcore_packets::NewMeshcoreCopy;
pub use radio_log::KeptLog;
mod notifications;
mod requests;
mod retention;
mod targets;
mod waypoints;
pub use waypoints::{Taken as WaypointTaken, WaypointSource};

/// A radio's button as stored: NULL for the one every radio has by default.
fn badge_json(badge: &Badge) -> Result<Option<String>> {
    if *badge == Badge::default() {
        return Ok(None);
    }
    Ok(Some(serde_json::to_string(badge)?))
}

/// The database's file, inside the data directory.
const DATABASE_FILE: &str = "meshctl.db";

/// A radio as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RadioRecord {
    pub id: RadioId,
    pub settings: RadioSettings,
    /// When it was last connected and in sync, in seconds since the epoch.
    pub last_connected: Option<i64>,
    /// How long ago its nodes have to have been heard to be on its map.
    pub map_max_age: Option<u32>,
    /// Whether its map shows its waypoints.
    pub map_waypoints: bool,
    /// The nodes whose tracks its map draws.
    pub map_tracks: Vec<u32>,
    /// What its battery shows, how it is told whether it runs on it, and
    /// what battery it is.
    pub battery: BatterySettings,
    /// Whether it is told where the device is.
    pub share_location: bool,
    /// Whether its MQTT broker's certificate is checked, over TLS.
    pub mqtt_verify: bool,
    /// What its links and coverages are worked out with, where changed.
    pub link_params: LinkParams,
}

#[derive(sqlx::FromRow)]
struct RadioRow {
    id: i64,
    name: String,
    kind: String,
    address: String,
    enabled: bool,
    shown: bool,
    badge: Option<String>,
    last_connected: Option<i64>,
    map_max_age: Option<i64>,
    map_waypoints: bool,
    map_tracks: Option<String>,
    power: String,
    battery_shown: String,
    battery_chemistry: String,
    share_location: bool,
    mqtt_verify: bool,
    link_params: Option<String>,
}

impl RadioRow {
    /// `None` for a kind this build does not know, which a newer one may have
    /// stored: it is left alone rather than lost.
    fn record(self) -> Option<RadioRecord> {
        Some(RadioRecord {
            id: self.id,
            settings: RadioSettings {
                name: self.name,
                kind: kind_from(&self.kind)?,
                address: self.address,
                enabled: self.enabled,
                shown: self.shown,
                // A button this build cannot read is shown as it is by default.
                badge: self
                    .badge
                    .and_then(|badge| serde_json::from_str(&badge).ok())
                    .unwrap_or_default(),
            },
            last_connected: self.last_connected,
            map_max_age: self.map_max_age.and_then(|age| u32::try_from(age).ok()),
            map_waypoints: self.map_waypoints,
            map_tracks: self
                .map_tracks
                .and_then(|tracks| serde_json::from_str(&tracks).ok())
                .unwrap_or_default(),
            // What this build does not know, as it is by default.
            battery: BatterySettings {
                shown: from_name(&self.battery_shown).unwrap_or_default(),
                power: from_name(&self.power).unwrap_or_default(),
                chemistry: from_name(&self.battery_chemistry).unwrap_or_default(),
            },
            share_location: self.share_location,
            mqtt_verify: self.mqtt_verify,
            // What this build cannot read, as if unchanged.
            link_params: self
                .link_params
                .and_then(|params| serde_json::from_str(&params).ok())
                .unwrap_or_default(),
        })
    }
}

#[derive(sqlx::FromRow)]
struct LocalRow {
    local_num: Option<i64>,
    local_firmware_version: Option<String>,
    local_hw_model: Option<String>,
    local_role: Option<String>,
    local_region: Option<String>,
    local_modem_preset: Option<String>,
}

#[derive(sqlx::FromRow)]
struct NodeRow {
    num: i64,
    long_name: Option<String>,
    short_name: Option<String>,
    hw_model: Option<String>,
    role: Option<String>,
    public_key: Option<Vec<u8>>,
    licensed: bool,
    unmessagable: bool,
    latitude: Option<f64>,
    longitude: Option<f64>,
    altitude: Option<i32>,
    position_radius: Option<i64>,
    position_source: Option<String>,
    last_heard: Option<i64>,
    snr: Option<f32>,
    rssi: Option<i32>,
    hops_away: Option<i64>,
    advert_hops: Option<i64>,
    route_hash_size: Option<i64>,
    route: Option<Vec<u8>>,
    via_mqtt: bool,
    favorite: bool,
    ignored: bool,
    muted: bool,
    battery_level: Option<i64>,
    voltage: Option<f32>,
    channel_utilization: Option<f32>,
}

impl NodeRow {
    fn node(self) -> Node {
        // A user is all four or nothing in the core; what was stored of it
        // came from one, so any of them means there was one.
        let user = (self.long_name.is_some() || self.short_name.is_some()).then(|| User {
            long_name: self.long_name.unwrap_or_default(),
            short_name: self.short_name.unwrap_or_default(),
            hw_model: self.hw_model.unwrap_or_default(),
            role: self.role.unwrap_or_default(),
            public_key: self.public_key.unwrap_or_default(),
            licensed: self.licensed,
            unmessagable: self.unmessagable,
        });
        let position = match (self.latitude, self.longitude) {
            (Some(latitude), Some(longitude)) => Some(Position {
                latitude,
                longitude,
                altitude: self.altitude,
                radius: self.position_radius.map(u32_from),
                source: self.position_source.as_deref().and_then(source_from),
            }),
            _ => None,
        };
        Node {
            num: u32_from(self.num),
            user,
            position,
            last_heard: self.last_heard.map(u32_from),
            snr: self.snr,
            rssi: self.rssi,
            hops_away: self.hops_away.map(u32_from),
            advert_hops: self.advert_hops.map(u32_from),
            route: self
                .route_hash_size
                .and_then(|size| u8::try_from(size).ok())
                .map(|hash_size| ContactPath {
                    hash_size,
                    path: self.route.unwrap_or_default(),
                }),
            via_mqtt: self.via_mqtt,
            favorite: self.favorite,
            ignored: self.ignored,
            muted: self.muted,
            battery_level: self.battery_level.map(u32_from),
            voltage: self.voltage,
            channel_utilization: self.channel_utilization,
            on_radio: None,
            status: None,
            status_at: None,
        }
    }
}

fn source_name(source: PositionSource) -> &'static str {
    match source {
        PositionSource::Manual => "manual",
        PositionSource::Internal => "internal",
        PositionSource::External => "external",
    }
}

fn source_from(name: &str) -> Option<PositionSource> {
    match name {
        "manual" => Some(PositionSource::Manual),
        "internal" => Some(PositionSource::Internal),
        "external" => Some(PositionSource::External),
        _ => None,
    }
}

/// SQLite has no unsigned integers; node numbers and times are stored as the
/// signed 64-bit ones they fit in, and come back the same way.
fn u32_from(value: i64) -> u32 {
    u32::try_from(value).unwrap_or_default()
}

/// Where in a conversation to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Span {
    /// The newest messages, or those older than one.
    Before(Option<MessageId>),
    /// Those newer than one.
    After(MessageId),
    /// One and those around it.
    Around(MessageId),
}

/// What to search a radio's messages for.
#[derive(Debug, Clone, Copy)]
pub struct MessageSearch<'a> {
    /// The words, each to be in the text.
    pub text: &'a str,
    /// Only in these conversations; in any, if none.
    pub peers: &'a [Peer],
    /// Only those this node wrote.
    pub author: Option<u32>,
    /// Only those whose sender gave this name: on a MeshCore channel, all
    /// that says who wrote.
    pub sender: Option<&'a str>,
    pub order: SearchOrder,
}

/// Which page of what a search finds: those older than a message, to read
/// further back the newest first; and past how many, for the most relevant.
#[derive(Debug, Clone, Copy, Default)]
pub struct SearchPage {
    pub before: Option<MessageId>,
    pub offset: u32,
}

/// The most words a search looks for; the rest are left out.
const SEARCH_WORDS: usize = 8;

/// Narrows a query on `message_view` to a radio's conversation.
fn push_peer(query: &mut sqlx::QueryBuilder<sqlx::Sqlite>, radio: RadioId, peer: Peer) {
    match peer {
        Peer::Channel { channel } => {
            query
                .push("channel_id = (SELECT channel_id FROM channel_slot WHERE radio_id = ")
                .push_bind(radio)
                .push(" AND slot = ")
                .push_bind(i64::from(channel))
                .push(")");
        }
        Peer::Node { node } => {
            let node = i64::from(node);
            query
                .push("radio_id = ")
                .push_bind(radio)
                .push(" AND to_num != ")
                .push_bind(i64::from(BROADCAST))
                .push(" AND ((outgoing = 1 AND to_num = ")
                .push_bind(node)
                .push(") OR (outgoing = 0 AND from_num = ")
                .push_bind(node)
                .push("))");
        }
    }
}

const NODE_UPSERT: &str = "INSERT INTO node (radio_id, num, long_name, short_name, hw_model, role,
        public_key, licensed, unmessagable,
        latitude, longitude, altitude, position_radius, position_source, last_heard, snr, rssi,
        hops_away, advert_hops, route_hash_size, route,
        via_mqtt, favorite, ignored, muted,
        battery_level, voltage, channel_utilization)
    VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
    ON CONFLICT (radio_id, num) DO UPDATE SET
        long_name = excluded.long_name, short_name = excluded.short_name,
        hw_model = excluded.hw_model, role = excluded.role,
        public_key = excluded.public_key, licensed = excluded.licensed,
        unmessagable = excluded.unmessagable,
        latitude = excluded.latitude, longitude = excluded.longitude,
        altitude = excluded.altitude, position_radius = excluded.position_radius,
        position_source = excluded.position_source,
        last_heard = excluded.last_heard,
        snr = excluded.snr, rssi = excluded.rssi, hops_away = excluded.hops_away,
        advert_hops = excluded.advert_hops,
        route_hash_size = excluded.route_hash_size, route = excluded.route,
        via_mqtt = excluded.via_mqtt, favorite = excluded.favorite,
        ignored = excluded.ignored, muted = excluded.muted,
        battery_level = excluded.battery_level, voltage = excluded.voltage,
        channel_utilization = excluded.channel_utilization";

async fn upsert_node<'e, E>(executor: E, radio: RadioId, node: &Node) -> Result<()>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let user = node.user.as_ref();
    sqlx::query(NODE_UPSERT)
        .bind(radio)
        .bind(i64::from(node.num))
        .bind(user.map(|u| &u.long_name))
        .bind(user.map(|u| &u.short_name))
        .bind(user.map(|u| &u.hw_model))
        .bind(user.map(|u| &u.role))
        .bind(user.map(|u| &u.public_key).filter(|key| !key.is_empty()))
        .bind(user.is_some_and(|u| u.licensed))
        .bind(user.is_some_and(|u| u.unmessagable))
        .bind(node.position.map(|p| p.latitude))
        .bind(node.position.map(|p| p.longitude))
        .bind(node.position.and_then(|p| p.altitude))
        .bind(node.position.and_then(|p| p.radius).map(i64::from))
        .bind(node.position.and_then(|p| p.source).map(source_name))
        .bind(node.last_heard.map(i64::from))
        .bind(node.snr)
        .bind(node.rssi)
        .bind(node.hops_away.map(i64::from))
        .bind(node.advert_hops.map(i64::from))
        .bind(node.route.as_ref().map(|r| i64::from(r.hash_size)))
        .bind(node.route.as_ref().map(|r| r.path.clone()))
        .bind(node.via_mqtt)
        .bind(node.favorite)
        .bind(node.ignored)
        .bind(node.muted)
        .bind(node.battery_level.map(i64::from))
        .bind(node.voltage)
        .bind(node.channel_utilization)
        .execute(executor)
        .await?;
    Ok(())
}

fn kind_name(kind: RadioKind) -> &'static str {
    match kind {
        RadioKind::Meshtastic => "meshtastic",
        RadioKind::Meshcore => "meshcore",
    }
}

/// A choice by the name the API gives it, as kept.
fn name_of(choice: impl serde::Serialize) -> String {
    match serde_json::to_value(choice) {
        Ok(serde_json::Value::String(name)) => name,
        _ => String::new(),
    }
}

/// A choice kept by its name; none for one this build does not know.
fn from_name<T: serde::de::DeserializeOwned>(name: &str) -> Option<T> {
    serde_json::from_value(serde_json::Value::String(name.to_owned())).ok()
}

fn kind_from(name: &str) -> Option<RadioKind> {
    match name {
        "meshtastic" => Some(RadioKind::Meshtastic),
        "meshcore" => Some(RadioKind::Meshcore),
        _ => None,
    }
}

#[derive(Clone)]
pub struct Store {
    pool: SqlitePool,
    /// The data directory it is in: none for one in memory.
    data: Option<std::path::PathBuf>,
}

impl Store {
    /// Opens the database in the data directory, creating both if need be,
    /// and brings its schema up to date.
    pub async fn open(data: &Path) -> Result<Self> {
        std::fs::create_dir_all(data)
            .with_context(|| format!("cannot create the data directory {}", data.display()))?;
        let base = SqliteConnectOptions::new()
            .filename(data.join(DATABASE_FILE))
            .create_if_missing(true)
            .foreign_keys(true);
        // Once, as it opens: what the file keeps for good, its write-ahead
        // log and what is cleaned away given back to the disk a little at a
        // time. Set on every connection, as before, a new one had to wait
        // for the file alone, and failed if another wrote for long.
        let first = base
            .clone()
            .auto_vacuum(SqliteAutoVacuum::Incremental)
            .journal_mode(SqliteJournalMode::Wal)
            .connect()
            .await
            .with_context(|| format!("cannot open the database in {}", data.display()))?;
        first.close().await?;
        // With the log, a write waits for the disk at its checkpoints, not
        // at each one: what a power cut can lose is the last few, never the
        // database.
        let options = base.synchronous(SqliteSynchronous::Normal);
        let pool = SqlitePoolOptions::new()
            .connect_with(options)
            .await
            .with_context(|| format!("cannot open the database in {}", data.display()))?;
        let mut store = Self::migrated(pool).await?;
        store.data = Some(data.to_owned());
        Ok(store)
    }

    /// A database that lives only as long as the process, for the tests.
    #[cfg(test)]
    pub async fn in_memory() -> Self {
        // One connection, or each would be a database of its own.
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        Self::migrated(pool).await.unwrap()
    }

    async fn migrated(pool: SqlitePool) -> Result<Self> {
        sqlx::migrate!("./migrations")
            .run(&pool)
            .await
            .context("cannot bring the database's schema up to date")?;
        Ok(Self { pool, data: None })
    }

    /// The data directory, where what is not in the database is kept: none
    /// for a database in memory.
    pub fn data(&self) -> Option<&Path> {
        self.data.as_deref()
    }

    /// Closes the database, leaving only its file behind.
    pub async fn close(&self) {
        self.pool.close().await;
    }

    /// The interface's preferences, or the defaults when none were set. A row
    /// that does not read, written by a newer meshctl, counts as none.
    pub async fn preferences(&self) -> Result<Preferences> {
        let row: Option<(String,)> =
            sqlx::query_as("SELECT value FROM preference WHERE key = 'interface'")
                .fetch_optional(&self.pool)
                .await?;
        Ok(row
            .and_then(|(value,)| {
                serde_json::from_str(&value)
                    .inspect_err(|err| tracing::warn!(%err, "ignoring the stored preferences"))
                    .ok()
            })
            .unwrap_or_default())
    }

    /// What the app meshctl runs within was set to, or the defaults.
    pub async fn app_settings(&self) -> Result<meshctl_api::AppSettings> {
        let row: Option<(String,)> =
            sqlx::query_as("SELECT value FROM preference WHERE key = 'app'")
                .fetch_optional(&self.pool)
                .await?;
        Ok(row
            .and_then(|(value,)| serde_json::from_str(&value).ok())
            .unwrap_or_default())
    }

    pub async fn set_app_settings(&self, settings: &meshctl_api::AppSettings) -> Result<()> {
        sqlx::query(
            "INSERT INTO preference (key, value) VALUES ('app', ?) \
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        )
        .bind(serde_json::to_string(settings)?)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn set_preferences(&self, preferences: &Preferences) -> Result<()> {
        sqlx::query(
            "INSERT INTO preference (key, value) VALUES ('interface', ?) \
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        )
        .bind(serde_json::to_string(preferences)?)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// The emojis picked in the interface, the most used first and, among
    /// as used, the latest: under 'emojis' in the preferences, as JSON.
    pub async fn emojis(&self) -> Result<Vec<String>> {
        Ok(ranked(self.emoji_uses().await?))
    }

    /// Counts an emoji picked at `at` (seconds since the epoch), and gives the
    /// emojis as [`Self::emojis`] does. Only the most used are kept.
    pub async fn use_emoji(&self, emoji: &str, at: i64) -> Result<Vec<String>> {
        let mut uses = self.emoji_uses().await?;
        match uses.iter_mut().find(|u| u.emoji == emoji) {
            Some(used) => {
                used.count += 1;
                used.last = at;
            }
            None => uses.push(EmojiUse {
                emoji: emoji.to_owned(),
                count: 1,
                last: at,
            }),
        }
        sort_uses(&mut uses);
        uses.truncate(EMOJIS_KEPT);
        sqlx::query(
            "INSERT INTO preference (key, value) VALUES ('emojis', ?) \
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        )
        .bind(serde_json::to_string(&uses)?)
        .execute(&self.pool)
        .await?;
        Ok(ranked(uses))
    }

    async fn emoji_uses(&self) -> Result<Vec<EmojiUse>> {
        let row: Option<(String,)> =
            sqlx::query_as("SELECT value FROM preference WHERE key = 'emojis'")
                .fetch_optional(&self.pool)
                .await?;
        Ok(row
            .and_then(|(value,)| serde_json::from_str(&value).ok())
            .unwrap_or_default())
    }

    pub async fn radios(&self) -> Result<Vec<RadioRecord>> {
        let rows: Vec<RadioRow> = sqlx::query_as(
            "SELECT id, name, kind, address, enabled, shown, badge, last_connected, map_max_age,
                map_waypoints, map_tracks, power, battery_shown, battery_chemistry, share_location,
                mqtt_verify, link_params
            FROM radio ORDER BY position, id",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().filter_map(RadioRow::record).collect())
    }

    pub async fn radio(&self, id: RadioId) -> Result<Option<RadioRecord>> {
        let row: Option<RadioRow> = sqlx::query_as(
            "SELECT id, name, kind, address, enabled, shown, badge, last_connected, map_max_age,
                map_waypoints, map_tracks, power, battery_shown, battery_chemistry, share_location,
                mqtt_verify, link_params
            FROM radio WHERE id = ?",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.and_then(RadioRow::record))
    }

    pub async fn add_radio(&self, settings: &RadioSettings) -> Result<RadioRecord> {
        let id = sqlx::query(
            "INSERT INTO radio (name, kind, address, enabled, shown, badge, position, created_at)
            VALUES (?, ?, ?, ?, ?, ?, (SELECT COALESCE(MAX(position), 0) + 1 FROM radio), ?)",
        )
        .bind(&settings.name)
        .bind(kind_name(settings.kind))
        .bind(&settings.address)
        .bind(settings.enabled)
        .bind(settings.shown)
        .bind(badge_json(&settings.badge)?)
        .bind(now())
        .execute(&self.pool)
        .await?
        .last_insert_rowid();
        Ok(RadioRecord {
            id,
            settings: settings.clone(),
            last_connected: None,
            map_max_age: None,
            map_waypoints: true,
            map_tracks: Vec::new(),
            battery: BatterySettings::default(),
            share_location: false,
            mqtt_verify: true,
            link_params: LinkParams::default(),
        })
    }

    /// Changes a radio; `false` if there is no such radio.
    pub async fn update_radio(&self, id: RadioId, settings: &RadioSettings) -> Result<bool> {
        let changed = sqlx::query(
            "UPDATE radio SET name = ?, kind = ?, address = ?, enabled = ?, shown = ?, badge = ?
            WHERE id = ?",
        )
        .bind(&settings.name)
        .bind(kind_name(settings.kind))
        .bind(&settings.address)
        .bind(settings.enabled)
        .bind(settings.shown)
        .bind(badge_json(&settings.badge)?)
        .bind(id)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(changed > 0)
    }

    /// Where the map was left for a radio: `None` if there is no such radio,
    /// `Some(None)` if it was never moved.
    pub async fn map_view(&self, radio: RadioId) -> Result<Option<Option<MapView>>> {
        let row: Option<(Option<String>,)> =
            sqlx::query_as("SELECT map_view FROM radio WHERE id = ?")
                .bind(radio)
                .fetch_optional(&self.pool)
                .await?;
        // One this build cannot read is as none.
        Ok(row.map(|(view,)| view.and_then(|view| serde_json::from_str(&view).ok())))
    }

    /// Keeps where the map was left for a radio; `false` if there is none.
    pub async fn set_map_view(&self, radio: RadioId, view: &MapView) -> Result<bool> {
        let changed = sqlx::query("UPDATE radio SET map_view = ? WHERE id = ?")
            .bind(serde_json::to_string(view)?)
            .bind(radio)
            .execute(&self.pool)
            .await?
            .rows_affected();
        Ok(changed > 0)
    }

    /// Keeps how long ago a radio's nodes have to have been heard to be on
    /// its map; `false` if there is no such radio.
    pub async fn set_map_max_age(&self, radio: RadioId, max_age: Option<u32>) -> Result<bool> {
        let changed = sqlx::query("UPDATE radio SET map_max_age = ? WHERE id = ?")
            .bind(max_age.map(i64::from))
            .bind(radio)
            .execute(&self.pool)
            .await?
            .rows_affected();
        Ok(changed > 0)
    }

    /// Keeps the nodes whose tracks a radio's map draws; `false` if there is
    /// no such radio.
    pub async fn set_map_tracks(&self, radio: RadioId, tracks: &[u32]) -> Result<bool> {
        let changed = sqlx::query("UPDATE radio SET map_tracks = ? WHERE id = ?")
            .bind(
                (!tracks.is_empty())
                    .then(|| serde_json::to_string(tracks))
                    .transpose()?,
            )
            .bind(radio)
            .execute(&self.pool)
            .await?
            .rows_affected();
        Ok(changed > 0)
    }

    /// Keeps what a radio's links and coverages are worked out with;
    /// `false` if there is no such radio.
    pub async fn set_link_params(&self, radio: RadioId, params: &LinkParams) -> Result<bool> {
        let changed = sqlx::query("UPDATE radio SET link_params = ? WHERE id = ?")
            .bind(serde_json::to_string(params)?)
            .bind(radio)
            .execute(&self.pool)
            .await?
            .rows_affected();
        Ok(changed > 0)
    }

    /// Keeps whether a radio is told where the device is; `false` if there
    /// is no such radio.
    pub async fn set_share_location(&self, radio: RadioId, share: bool) -> Result<bool> {
        let changed = sqlx::query("UPDATE radio SET share_location = ? WHERE id = ?")
            .bind(share)
            .bind(radio)
            .execute(&self.pool)
            .await?
            .rows_affected();
        Ok(changed > 0)
    }

    /// Keeps whether a radio's MQTT broker has its certificate checked;
    /// `false` if there is no such radio.
    pub async fn set_mqtt_verify(&self, radio: RadioId, verify: bool) -> Result<bool> {
        let changed = sqlx::query("UPDATE radio SET mqtt_verify = ? WHERE id = ?")
            .bind(verify)
            .bind(radio)
            .execute(&self.pool)
            .await?
            .rows_affected();
        Ok(changed > 0)
    }

    /// Keeps a radio's battery settings; `false` if there is no such radio.
    pub async fn set_battery(&self, radio: RadioId, battery: BatterySettings) -> Result<bool> {
        let changed = sqlx::query(
            "UPDATE radio SET battery_shown = ?, power = ?, battery_chemistry = ? WHERE id = ?",
        )
        .bind(name_of(battery.shown))
        .bind(name_of(battery.power))
        .bind(name_of(battery.chemistry))
        .bind(radio)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(changed > 0)
    }

    /// Puts the radios in the order given, which names each of them once.
    pub async fn set_radio_order(&self, radios: &[RadioId]) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        for (position, id) in radios.iter().enumerate() {
            sqlx::query("UPDATE radio SET position = ? WHERE id = ?")
                .bind(position as i64 + 1)
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Removes a radio; `false` if there is no such radio.
    pub async fn remove_radio(&self, id: RadioId) -> Result<bool> {
        let removed = sqlx::query("DELETE FROM radio WHERE id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?
            .rows_affected();
        Ok(removed > 0)
    }

    /// The radio as it last described itself, if it ever did.
    pub async fn local(&self, radio: RadioId) -> Result<Option<LocalNode>> {
        let row: Option<LocalRow> = sqlx::query_as(
            "SELECT local_num, local_firmware_version, local_hw_model, local_role, local_region,
                local_modem_preset
            FROM radio WHERE id = ?",
        )
        .bind(radio)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.and_then(|row| {
            Some(LocalNode {
                num: u32_from(row.local_num?),
                firmware_version: row.local_firmware_version,
                hw_model: row.local_hw_model,
                role: row.local_role,
                region: row.local_region,
                modem_preset: row.local_modem_preset,
                // Not kept: only of use while it is connected.
                hop_limit: None,
            })
        }))
    }

    /// Every node the radio has heard.
    pub async fn nodes(&self, radio: RadioId) -> Result<Vec<Node>> {
        let rows: Vec<NodeRow> = sqlx::query_as(
            "SELECT num, long_name, short_name, hw_model, role, public_key, licensed, unmessagable,
                latitude, longitude, altitude, position_radius, position_source,
                last_heard, snr, rssi, hops_away, advert_hops, route_hash_size, route,
                via_mqtt, favorite, ignored, muted,
                battery_level, voltage,
                channel_utilization
            FROM node WHERE radio_id = ?",
        )
        .bind(radio)
        .fetch_all(&self.pool)
        .await?;
        let mut nodes: Vec<Node> = rows.into_iter().map(NodeRow::node).collect();
        // What each said of itself last: always kept, as each node's latest
        // of each kind is.
        let said: Vec<(i64, Vec<u8>, i64)> = sqlx::query_as(
            "SELECT p.from_num, p.payload, p.at FROM packet p JOIN packet_seen s ON s.packet = p.id
            WHERE s.radio_id = ? AND p.portnum = ? ORDER BY p.at, p.id",
        )
        .bind(radio)
        .bind(meshctl_proto::meshtastic::PortNum::NodeStatusApp as i32)
        .fetch_all(&self.pool)
        .await?;
        let mut statuses = HashMap::new();
        for (from, payload, at) in said {
            use prost::Message as _;
            if let Ok(status) = meshctl_proto::meshtastic::StatusMessage::decode(payload.as_slice())
            {
                statuses.insert(from, (status.status, at));
            }
        }
        for node in &mut nodes {
            if let Some((status, at)) = statuses.remove(&i64::from(node.num)) {
                node.status = meshctl_core::mesh::status_of(&status);
                node.status_at = u32::try_from(at).ok();
            }
        }
        Ok(nodes)
    }

    /// The latest packets a radio heard from a node on a port, each as its
    /// hearing and what it carries, the latest first, up to so many.
    pub async fn latest_payloads(
        &self,
        radio: RadioId,
        from: u32,
        portnum: i32,
        limit: u32,
    ) -> Result<Vec<(SightingId, Vec<u8>)>> {
        Ok(sqlx::query_as(
            "SELECT s.id, p.payload FROM packet p JOIN packet_seen s ON s.packet = p.id
            WHERE s.radio_id = ? AND p.from_num = ? AND p.portnum = ?
            ORDER BY p.at DESC, p.id DESC LIMIT ?",
        )
        .bind(radio)
        .bind(i64::from(from))
        .bind(portnum)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }

    /// The telemetry a radio heard from a node since a time, each as when it
    /// was heard and what it carries, the oldest first.
    pub async fn telemetry_since(
        &self,
        radio: RadioId,
        from: u32,
        since: i64,
    ) -> Result<Vec<(i64, Vec<u8>)>> {
        Ok(sqlx::query_as(
            "SELECT s.at, p.payload FROM packet p JOIN packet_seen s ON s.packet = p.id
            WHERE s.radio_id = ? AND p.from_num = ? AND p.portnum = ? AND p.at >= ?
            ORDER BY s.at",
        )
        .bind(radio)
        .bind(i64::from(from))
        .bind(meshctl_proto::meshtastic::PortNum::TelemetryApp as i32)
        .bind(since)
        .fetch_all(&self.pool)
        .await?)
    }

    /// The positions a radio heard a node send since a time, each as when it
    /// was heard and what it carries, the oldest first.
    pub async fn positions_since(
        &self,
        radio: RadioId,
        from: u32,
        since: i64,
    ) -> Result<Vec<(i64, Vec<u8>)>> {
        Ok(sqlx::query_as(
            "SELECT s.at, p.payload FROM packet p JOIN packet_seen s ON s.packet = p.id
            WHERE s.radio_id = ? AND p.from_num = ? AND p.portnum = ? AND p.at >= ?
            ORDER BY s.at",
        )
        .bind(radio)
        .bind(i64::from(from))
        .bind(meshctl_proto::meshtastic::PortNum::PositionApp as i32)
        .bind(since)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Where a MeshCore radio heard a node's adverts say it is since a time,
    /// each as when, its latitude and its longitude, the oldest first.
    pub async fn advert_positions_since(
        &self,
        radio: RadioId,
        from: u32,
        since: i64,
    ) -> Result<Vec<(i64, f64, f64)>> {
        Ok(sqlx::query_as(
            "SELECT at, latitude, longitude FROM (
                SELECT at, json_extract(info, '$.latitude') AS latitude,
                    json_extract(info, '$.longitude') AS longitude
                FROM meshcore_packet
                WHERE radio_id = ? AND from_num = ? AND payload_type = 4 AND at >= ?
            ) WHERE latitude IS NOT NULL AND longitude IS NOT NULL
            ORDER BY at",
        )
        .bind(radio)
        .bind(i64::from(from))
        .bind(since)
        .fetch_all(&self.pool)
        .await?)
    }

    /// How a radio heard a node directly since a time, each hearing as when,
    /// its SNR and its RSSI, the oldest first: not relayed, nor through MQTT.
    pub async fn signal_since(
        &self,
        radio: RadioId,
        from: u32,
        since: i64,
    ) -> Result<Vec<(i64, f64, Option<i64>)>> {
        Ok(sqlx::query_as(
            "SELECT s.at, s.snr, s.rssi FROM packet p JOIN packet_seen s ON s.packet = p.id
            WHERE s.radio_id = ? AND p.from_num = ? AND p.at >= ?
                AND s.snr IS NOT NULL AND s.hop_limit = s.hop_start AND s.via_mqtt = 0
            ORDER BY s.at",
        )
        .bind(radio)
        .bind(i64::from(from))
        .bind(since)
        .fetch_all(&self.pool)
        .await?)
    }

    /// How many hops each packet a radio heard from a node since a time took,
    /// as when it was heard and the hops, the oldest first: not through MQTT,
    /// and only when the packet says how many it started with, as firmware
    /// before 2.3 does not.
    pub async fn hops_since(
        &self,
        radio: RadioId,
        from: u32,
        since: i64,
    ) -> Result<Vec<(i64, i64)>> {
        Ok(sqlx::query_as(
            "SELECT s.at, s.hop_start - s.hop_limit FROM packet p JOIN packet_seen s ON s.packet = p.id
            WHERE s.radio_id = ? AND p.from_num = ? AND p.at >= ?
                AND s.hop_start > 0 AND s.hop_start >= s.hop_limit AND s.via_mqtt = 0
            ORDER BY s.at",
        )
        .bind(radio)
        .bind(i64::from(from))
        .bind(since)
        .fetch_all(&self.pool)
        .await?)
    }

    /// When a radio first heard a node's telemetry, or the node directly,
    /// if it ever did: how far back its charts can go.
    pub async fn oldest_telemetry(&self, radio: RadioId, from: u32) -> Result<Option<i64>> {
        Ok(sqlx::query_scalar(
            "SELECT min(s.at) FROM packet p JOIN packet_seen s ON s.packet = p.id
            WHERE s.radio_id = ? AND p.from_num = ? AND (p.portnum = ?
                OR (s.snr IS NOT NULL AND s.hop_limit = s.hop_start AND s.via_mqtt = 0))",
        )
        .bind(radio)
        .bind(i64::from(from))
        .bind(meshctl_proto::meshtastic::PortNum::TelemetryApp as i32)
        .fetch_one(&self.pool)
        .await?)
    }

    pub async fn save_node(&self, radio: RadioId, node: &Node) -> Result<()> {
        upsert_node(&self.pool, radio, node).await
    }

    /// Forgets a node a radio forgot: out of its node list, and out of the
    /// tracks its map draws, what was heard of it kept. Whether its track
    /// was drawn, for the radios to be told of anew.
    pub async fn remove_node(&self, radio: RadioId, num: u32) -> Result<bool> {
        let num = i64::from(num);
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        sqlx::query("DELETE FROM node WHERE radio_id = ? AND num = ?")
            .bind(radio)
            .bind(num)
            .execute(&mut *tx)
            .await?;
        let tracked = sqlx::query(
            "UPDATE radio SET map_tracks = (
                SELECT CASE WHEN count(*) = 0 THEN NULL ELSE json_group_array(value) END
                FROM json_each(radio.map_tracks) WHERE value != ?
            )
            WHERE id = ? AND EXISTS (
                SELECT 1 FROM json_each(radio.map_tracks) WHERE value = ?
            )",
        )
        .bind(num)
        .bind(radio)
        .bind(num)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        tx.commit().await?;
        Ok(tracked > 0)
    }

    /// Forgets all a radio has of a node: what it was asked and the routes
    /// traced to it, the conversation with it, and what it was heard to send,
    /// its telemetry with it. What it wrote in channels stays: it is theirs.
    pub async fn forget_node(&self, radio: RadioId, num: u32) -> Result<()> {
        let num = i64::from(num);
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        sqlx::query("DELETE FROM request WHERE radio_id = ? AND node = ?")
            .bind(radio)
            .bind(num)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM conversation_read WHERE radio_id = ? AND node = ?")
            .bind(radio)
            .bind(num)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM conversation_mute WHERE radio_id = ? AND node = ?")
            .bind(radio)
            .bind(num)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "DELETE FROM message WHERE radio_id = ? AND to_num != ?
                AND (from_num = ? OR to_num = ?)",
        )
        .bind(radio)
        .bind(i64::from(BROADCAST))
        .bind(num)
        .bind(num)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "DELETE FROM packet_seen WHERE radio_id = ?
                AND packet IN (SELECT id FROM packet WHERE from_num = ?)",
        )
        .bind(radio)
        .bind(num)
        .execute(&mut *tx)
        .await?;
        // What no radio heard any longer.
        sqlx::query(
            "DELETE FROM packet WHERE from_num = ?
                AND NOT EXISTS (SELECT 1 FROM packet_seen s WHERE s.packet = packet.id)",
        )
        .bind(num)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Everything a radio said when it synced, at once: itself, every node it
    /// knows, and that it was connected then.
    pub async fn save_sync(
        &self,
        radio: RadioId,
        local: Option<&LocalNode>,
        nodes: &[Node],
        at: i64,
    ) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "UPDATE radio SET last_connected = ?, local_num = ?, local_firmware_version = ?,
                local_hw_model = ?, local_role = ?, local_region = ?, local_modem_preset = ?
            WHERE id = ?",
        )
        .bind(at)
        .bind(local.map(|l| i64::from(l.num)))
        .bind(local.and_then(|l| l.firmware_version.as_ref()))
        .bind(local.and_then(|l| l.hw_model.as_ref()))
        .bind(local.and_then(|l| l.role.as_ref()))
        .bind(local.and_then(|l| l.region.as_ref()))
        .bind(local.and_then(|l| l.modem_preset.as_ref()))
        .bind(radio)
        .execute(&mut *tx)
        .await?;
        for node in nodes {
            upsert_node(&mut *tx, radio, node).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// That the radio was connected until `at`.
    pub async fn set_last_connected(&self, radio: RadioId, at: i64) -> Result<()> {
        sqlx::query("UPDATE radio SET last_connected = ? WHERE id = ?")
            .bind(at)
            .bind(radio)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Keeps a message; `None` if it was already kept, as a message replayed
    /// on reconnecting is.
    /// Keeps a packet a radio heard: the packet, once whoever hears it, and
    /// this radio's hearing of it. `None` when this radio had already heard
    /// it, as when it replays packets on reconnecting.
    pub async fn add_packet(&self, radio: RadioId, heard: &Heard) -> Result<Option<PacketRow>> {
        let mut tx = self.pool.begin().await?;
        // A packet first heard encrypted is read in full once a radio that can
        // decrypt it hears it too.
        sqlx::query(
            "INSERT INTO packet (packet_id, from_num, to_num, portnum, payload, request_id,
                reply_id, want_response, pki, kind, at)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            ON CONFLICT (from_num, packet_id) DO UPDATE SET
                portnum = excluded.portnum,
                payload = excluded.payload,
                kind = excluded.kind,
                request_id = excluded.request_id,
                reply_id = excluded.reply_id,
                want_response = excluded.want_response
            WHERE packet.portnum IS NULL AND excluded.portnum IS NOT NULL",
        )
        .bind(i64::from(heard.packet_id))
        .bind(i64::from(heard.from))
        .bind(i64::from(heard.to))
        .bind(heard.portnum)
        .bind(&heard.payload)
        .bind(heard.request_id.map(i64::from))
        .bind(heard.reply_id.map(i64::from))
        .bind(heard.want_response)
        .bind(heard.pki)
        .bind(retention::telemetry_kind(heard.portnum, &heard.payload))
        .bind(i64::from(heard.at))
        .execute(&mut *tx)
        .await?;
        let (packet,): (i64,) =
            sqlx::query_as("SELECT id FROM packet WHERE from_num = ? AND packet_id = ?")
                .bind(i64::from(heard.from))
                .bind(i64::from(heard.packet_id))
                .fetch_one(&mut *tx)
                .await?;
        let channel = chat_of_slot(&mut tx, radio, heard.channel, i64::from(heard.at)).await?;
        let seen = sqlx::query(
            "INSERT INTO packet_seen (packet, radio_id, channel, channel_id, at, snr, rssi,
                hop_limit, hop_start, relay_node, via_mqtt)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            ON CONFLICT (packet, radio_id) DO NOTHING",
        )
        .bind(packet)
        .bind(radio)
        .bind(i64::from(heard.channel))
        .bind(channel)
        .bind(i64::from(heard.at))
        .bind(heard.snr)
        .bind(heard.rssi)
        .bind(i64::from(heard.hop_limit))
        .bind(i64::from(heard.hop_start))
        .bind(heard.relay_node.map(i64::from))
        .bind(heard.via_mqtt)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        if seen.rows_affected() == 0 {
            return Ok(None);
        }
        self.sighting(seen.last_insert_rowid()).await
    }

    /// How a radio heard, or sent, the packet that carried one of its
    /// messages: none if it kept no such hearing.
    pub async fn message_sighting(
        &self,
        radio: RadioId,
        id: MessageId,
    ) -> Result<Option<PacketRow>> {
        let seen: Option<(i64,)> = sqlx::query_as(
            "SELECT s.id FROM message m
                JOIN packet p ON p.packet_id = m.packet_id AND p.from_num = m.from_num
                JOIN packet_seen s ON s.packet = p.id AND s.radio_id = m.radio_id
            WHERE m.radio_id = ? AND m.id = ?",
        )
        .bind(radio)
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        match seen {
            Some((seen,)) => self.sighting(seen).await,
            None => Ok(None),
        }
    }

    /// A radio's hearing of a packet, with the packet.
    pub async fn sighting(&self, id: SightingId) -> Result<Option<PacketRow>> {
        let row = sqlx::query_as(
            "SELECT s.id, p.packet_id, p.from_num, p.to_num,
                coalesce(
                    (SELECT min(c.slot) FROM channel_slot c WHERE c.channel_id = s.channel_id),
                    s.channel
                ) AS channel,
                p.portnum, p.payload,
                p.request_id, p.reply_id, p.want_response, p.pki, s.at, s.snr, s.rssi,
                s.hop_limit, s.hop_start, s.relay_node, s.via_mqtt
            FROM packet_seen s JOIN packet p ON p.id = s.packet
            WHERE s.id = ?",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row)
    }

    /// The packets a radio heard, the newest first: those heard before a
    /// hearing, with `before`, and those from or to a node, with `node`.
    pub async fn packets(
        &self,
        radio: RadioId,
        before: Option<SightingId>,
        filter: &PacketFilter,
        limit: u32,
    ) -> Result<Vec<PacketRow>> {
        // The channel's slot now, where it has one, the slot it was heard on
        // otherwise: as the packet shows it, and as it is filtered by.
        const SLOT: &str = "coalesce(
                (SELECT min(c.slot) FROM channel_slot c WHERE c.channel_id = s.channel_id),
                s.channel
            )";
        let mut query = sqlx::QueryBuilder::new(format!(
            "SELECT s.id, p.packet_id, p.from_num, p.to_num, {SLOT} AS channel,
                p.portnum, p.payload,
                p.request_id, p.reply_id, p.want_response, p.pki, s.at, s.snr, s.rssi,
                s.hop_limit, s.hop_start, s.relay_node, s.via_mqtt
            FROM packet_seen s JOIN packet p ON p.id = s.packet
            WHERE s.radio_id = "
        ));
        query.push_bind(radio);
        if let Some(before) = before {
            query.push(" AND s.id < ").push_bind(before);
        }
        if let Some(kind) = filter.kind {
            let ports = crate::packets::portnums(kind);
            match kind {
                PacketKind::Encrypted => {
                    query.push(" AND p.portnum IS NULL");
                }
                PacketKind::Other => {
                    query.push(" AND p.portnum IS NOT NULL AND p.portnum NOT IN (");
                    let mut list = query.separated(", ");
                    for port in ports {
                        list.push_bind(port);
                    }
                    query.push(")");
                }
                _ => {
                    query.push(" AND p.portnum IN (");
                    let mut list = query.separated(", ");
                    for port in ports {
                        list.push_bind(port);
                    }
                    query.push(")");
                }
            }
        }
        if let Some(channel) = filter.channel {
            query
                .push(format!(" AND {SLOT} = "))
                .push_bind(i64::from(channel));
        }
        match filter.reach {
            Some(PacketReach::Direct) => {
                query.push(" AND s.via_mqtt = 0 AND s.hop_start > 0 AND s.hop_start = s.hop_limit");
            }
            Some(PacketReach::Mesh) => {
                query.push(" AND s.via_mqtt = 0 AND s.hop_start > 0 AND s.hop_start > s.hop_limit");
            }
            Some(PacketReach::Mqtt) => {
                query.push(" AND s.via_mqtt = 1");
            }
            None => {}
        }
        if let Some(node) = filter.node.map(i64::from) {
            query
                .push(" AND (p.from_num = ")
                .push_bind(node)
                .push(" OR p.to_num = ")
                .push_bind(node)
                .push(")");
        }
        if let Some(num) = filter.not_from {
            query.push(" AND p.from_num != ").push_bind(i64::from(num));
        }
        query
            .push(" ORDER BY s.id DESC LIMIT ")
            .push_bind(i64::from(limit));
        let rows = query.build_query_as().fetch_all(&self.pool).await?;
        Ok(rows)
    }

    /// Keeps a message: a channel message in the conversation of the
    /// channel in its slot now.
    pub async fn add_message(
        &self,
        radio: RadioId,
        message: &NewMessageRow,
    ) -> Result<Option<Message>> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let channel = if message.to == BROADCAST {
            Some(chat_of_slot(&mut tx, radio, message.channel, message.at).await?)
        } else {
            None
        };
        let id = sqlx::query(
            "INSERT INTO message (radio_id, packet_id, from_num, sender_name, to_num, channel,
                channel_id, text, at, outgoing, status, reply_id, emoji, snr, rssi, hops_away,
                via_mqtt, scope, sent_at, author_num, latitude, longitude, altitude, radius)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
            ON CONFLICT (radio_id, from_num, packet_id) DO NOTHING",
        )
        .bind(radio)
        .bind(i64::from(message.packet_id))
        .bind(i64::from(message.from))
        .bind(&message.sender_name)
        .bind(i64::from(message.to))
        .bind(i64::from(message.channel))
        .bind(channel)
        .bind(&message.text)
        .bind(message.at)
        .bind(message.outgoing)
        .bind(status_name(message.status))
        .bind(message.reply_id.map(i64::from))
        .bind(message.emoji)
        .bind(message.snr)
        .bind(message.rssi)
        .bind(message.hops_away.map(i64::from))
        .bind(message.via_mqtt)
        .bind(&message.scope)
        .bind(message.sent_at)
        .bind(message.author.map(i64::from))
        .bind(message.position.map(|p| p.latitude))
        .bind(message.position.map(|p| p.longitude))
        .bind(message.position.and_then(|p| p.altitude))
        .bind(message.position.and_then(|p| p.radius).map(i64::from))
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        if id.rows_affected() == 0 {
            return Ok(None);
        }
        self.message(id.last_insert_rowid()).await
    }

    /// A message sent once it was waiting its turn: the packet id it went
    /// with, how far it is, and when it went by the radio's clock. None if
    /// it is no longer waiting, as forgotten meanwhile.
    pub async fn message_sent(
        &self,
        id: MessageId,
        packet_id: u32,
        status: MessageStatus,
        sent_at: Option<i64>,
    ) -> Result<Option<Message>> {
        let done = sqlx::query(
            "UPDATE message SET packet_id = ?, status = ?, sent_at = ?, error = NULL,
                via_mqtt = 0
            WHERE id = ? AND status = 'queued'",
        )
        .bind(i64::from(packet_id))
        .bind(status_name(status))
        .bind(sent_at)
        .bind(id)
        .execute(&self.pool)
        .await?;
        if done.rows_affected() == 0 {
            return Ok(None);
        }
        self.message(id).await
    }

    /// Keeps the region a message sent went flooded in, by its id: as it
    /// is now, or none if there is no such message.
    pub async fn set_message_scope(&self, id: MessageId, scope: &str) -> Result<Option<Message>> {
        let done = sqlx::query("UPDATE message SET scope = ? WHERE id = ?")
            .bind(scope)
            .bind(id)
            .execute(&self.pool)
            .await?;
        if done.rows_affected() == 0 {
            return Ok(None);
        }
        self.message(id).await
    }

    /// Sets what became of a message sent, by its id, and why if it failed.
    /// False if there is no such message.
    pub async fn set_message_status(
        &self,
        id: MessageId,
        status: MessageStatus,
        error: Option<&str>,
    ) -> Result<bool> {
        let done = sqlx::query("UPDATE message SET status = ?, error = ? WHERE id = ?")
            .bind(status_name(status))
            .bind(error)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(done.rows_affected() > 0)
    }

    /// Fails every message still waiting its turn, as meshctl starts: what
    /// waited went with the meshctl that stopped. How many.
    pub async fn fail_queued(&self) -> Result<u64> {
        let done = sqlx::query(
            "UPDATE message SET status = 'failed', error = 'NOT_SENT' WHERE status = 'queued'",
        )
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected())
    }

    pub(crate) async fn message(&self, id: MessageId) -> Result<Option<Message>> {
        let row: Option<MessageRow> = sqlx::query_as("SELECT * FROM message_view WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(row.map(MessageRow::message))
    }

    /// Takes in the answer to a message sent: `from` is who answered, `way`
    /// how the radio heard it. Returns what became of the message, if there
    /// is such a message.
    pub async fn ack(
        &self,
        radio: RadioId,
        packet_id: u32,
        from: u32,
        error: Option<&str>,
        way: AckWay,
    ) -> Result<Option<Answered>> {
        let row: Option<(i64, i64, String, bool)> = sqlx::query_as(
            "SELECT id, to_num, status, via_mqtt FROM message
            WHERE radio_id = ? AND outgoing = 1 AND packet_id = ?
            ORDER BY id DESC LIMIT 1",
        )
        .bind(radio)
        .bind(i64::from(packet_id))
        .fetch_optional(&self.pool)
        .await?;
        let Some((id, to, status, via_mqtt)) = row else {
            return Ok(None);
        };
        // Got by someone through MQTT, whatever the radio says later: on a
        // channel, anyone there; a direct message, only the one it went to.
        // Its own copy back from the broker, as the radio uplinks every
        // direct message, says nothing of that one.
        let to_channel = to == i64::from(BROADCAST);
        let via_mqtt = via_mqtt
            || (error.is_none() && way == AckWay::Mqtt && (to_channel || i64::from(from) == to));
        let status = match (error, status_from(&status)) {
            // Once delivered, a late answer from a relay changes nothing.
            (_, MessageStatus::Delivered) => MessageStatus::Delivered,
            (Some(_), _) => MessageStatus::Failed,
            (None, _) if i64::from(from) == to => MessageStatus::Delivered,
            // A copy got back off the air says no radio passed it on: the
            // radio goes on until one does, or gives up.
            (None, status) if way != AckWay::Air => status,
            (None, _) => MessageStatus::Sent,
        };
        let error = error
            .filter(|_| status == MessageStatus::Failed)
            .map(str::to_owned);
        sqlx::query("UPDATE message SET status = ?, error = ?, via_mqtt = ? WHERE id = ?")
            .bind(status_name(status))
            .bind(&error)
            .bind(via_mqtt)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(Some(Answered {
            id,
            status,
            error,
            via_mqtt,
        }))
    }

    /// The messages exchanged with a peer, the newest `limit` before
    /// `before`, oldest first.
    /// How far a conversation of a radio was read, and how many messages
    /// others wrote in it after that: one's own and reactions not counted.
    pub async fn read_state(&self, radio: RadioId, peer: Peer) -> Result<(Option<MessageId>, u32)> {
        let (read, unread): (Option<i64>, i64) = match peer {
            Peer::Channel { channel } => {
                sqlx::query_as(
                    "WITH c AS (SELECT channel_id FROM channel_slot WHERE radio_id = ? AND slot = ?),
                    r AS (SELECT message_id FROM conversation_read WHERE channel_id = (SELECT channel_id FROM c))
                    SELECT (SELECT message_id FROM r),
                        (SELECT count(*) FROM message
                            WHERE channel_id = (SELECT channel_id FROM c)
                            AND outgoing = 0 AND emoji = 0
                            AND id > coalesce((SELECT message_id FROM r), 0))",
                )
                .bind(radio)
                .bind(i64::from(channel))
                .fetch_one(&self.pool)
                .await?
            }
            Peer::Node { node } => {
                sqlx::query_as(
                    "WITH r AS (SELECT message_id FROM conversation_read WHERE radio_id = ? AND node = ?)
                    SELECT (SELECT message_id FROM r),
                        (SELECT count(*) FROM message
                            WHERE radio_id = ? AND to_num != ? AND from_num = ?
                            AND outgoing = 0 AND emoji = 0
                            AND id > coalesce((SELECT message_id FROM r), 0))",
                )
                .bind(radio)
                .bind(i64::from(node))
                .bind(radio)
                .bind(i64::from(BROADCAST))
                .bind(i64::from(node))
                .fetch_one(&self.pool)
                .await?
            }
        };
        Ok((read, u32::try_from(unread).unwrap_or_default()))
    }

    /// How many messages others wrote in all the conversations of a radio
    /// that were not read yet: one's own and reactions not counted.
    pub async fn unread(&self, radio: RadioId) -> Result<u32> {
        let (unread,): (i64,) = sqlx::query_as(
            "SELECT count(*) FROM message m
            WHERE m.radio_id = ? AND m.outgoing = 0 AND m.emoji = 0
            AND NOT EXISTS (SELECT 1 FROM conversation_mute u
                WHERE CASE WHEN m.to_num = ?
                    THEN u.channel_id = m.channel_id
                    ELSE u.radio_id = m.radio_id AND u.node = m.from_num
                END)
            AND m.id > coalesce(
                CASE WHEN m.to_num = ?
                    THEN (SELECT r.message_id FROM conversation_read r WHERE r.channel_id = m.channel_id)
                    ELSE (SELECT r.message_id FROM conversation_read r
                        WHERE r.radio_id = m.radio_id AND r.node = m.from_num)
                END, 0)",
        )
        .bind(radio)
        .bind(i64::from(BROADCAST))
        .bind(i64::from(BROADCAST))
        .fetch_one(&self.pool)
        .await?;
        Ok(u32::try_from(unread).unwrap_or_default())
    }

    /// Whether a conversation of a radio is silenced.
    pub async fn muted(&self, radio: RadioId, peer: Peer) -> Result<bool> {
        let (muted,): (bool,) = match peer {
            Peer::Channel { channel } => {
                sqlx::query_as(
                    "SELECT EXISTS (SELECT 1 FROM conversation_mute u
                        JOIN channel_slot s ON s.channel_id = u.channel_id
                        WHERE s.radio_id = ? AND s.slot = ?)",
                )
                .bind(radio)
                .bind(i64::from(channel))
                .fetch_one(&self.pool)
                .await?
            }
            Peer::Node { node } => sqlx::query_as(
                "SELECT EXISTS (SELECT 1 FROM conversation_mute WHERE radio_id = ? AND node = ?)",
            )
            .bind(radio)
            .bind(i64::from(node))
            .fetch_one(&self.pool)
            .await?,
        };
        Ok(muted)
    }

    /// Silences a conversation of a radio, or no longer: a channel's
    /// wherever it goes. False for a channel with no slot on the radio.
    pub async fn set_muted(&self, radio: RadioId, peer: Peer, muted: bool) -> Result<bool> {
        match peer {
            Peer::Channel { channel } => {
                let Some((channel_id,)): Option<(i64,)> = sqlx::query_as(
                    "SELECT channel_id FROM channel_slot WHERE radio_id = ? AND slot = ?",
                )
                .bind(radio)
                .bind(i64::from(channel))
                .fetch_optional(&self.pool)
                .await?
                else {
                    return Ok(false);
                };
                let query = if muted {
                    "INSERT INTO conversation_mute (radio_id, channel_id) VALUES (?, ?)
                    ON CONFLICT (channel_id) WHERE channel_id IS NOT NULL DO NOTHING"
                } else {
                    "DELETE FROM conversation_mute WHERE radio_id = ? AND channel_id = ?"
                };
                sqlx::query(query)
                    .bind(radio)
                    .bind(channel_id)
                    .execute(&self.pool)
                    .await?;
            }
            Peer::Node { node } => {
                let query = if muted {
                    "INSERT INTO conversation_mute (radio_id, node) VALUES (?, ?)
                    ON CONFLICT (radio_id, node) WHERE node IS NOT NULL DO NOTHING"
                } else {
                    "DELETE FROM conversation_mute WHERE radio_id = ? AND node = ?"
                };
                sqlx::query(query)
                    .bind(radio)
                    .bind(i64::from(node))
                    .execute(&self.pool)
                    .await?;
            }
        }
        Ok(true)
    }

    /// Reads a conversation of a radio up to a message, never back: the
    /// newest read now. None for a channel with no slot on the radio.
    pub async fn mark_read(
        &self,
        radio: RadioId,
        peer: Peer,
        up_to: MessageId,
    ) -> Result<Option<MessageId>> {
        match peer {
            Peer::Channel { channel } => {
                let Some((channel_id,)): Option<(i64,)> = sqlx::query_as(
                    "SELECT channel_id FROM channel_slot WHERE radio_id = ? AND slot = ?",
                )
                .bind(radio)
                .bind(i64::from(channel))
                .fetch_optional(&self.pool)
                .await?
                else {
                    return Ok(None);
                };
                sqlx::query(
                    "INSERT INTO conversation_read (radio_id, channel_id, message_id) VALUES (?, ?, ?)
                    ON CONFLICT (channel_id) WHERE channel_id IS NOT NULL
                    DO UPDATE SET message_id = max(message_id, excluded.message_id)",
                )
                .bind(radio)
                .bind(channel_id)
                .bind(up_to)
                .execute(&self.pool)
                .await?;
            }
            Peer::Node { node } => {
                sqlx::query(
                    "INSERT INTO conversation_read (radio_id, node, message_id) VALUES (?, ?, ?)
                    ON CONFLICT (radio_id, node) WHERE node IS NOT NULL
                    DO UPDATE SET message_id = max(message_id, excluded.message_id)",
                )
                .bind(radio)
                .bind(i64::from(node))
                .bind(up_to)
                .execute(&self.pool)
                .await?;
            }
        }
        Ok(self.read_state(radio, peer).await?.0)
    }

    /// Forgets a message a radio keeps, and the reactions to it, which are
    /// part of it: only here, not on the mesh. The ids of those forgotten,
    /// the message's first; none if the radio keeps no such message.
    pub async fn forget_message(&self, radio: RadioId, id: MessageId) -> Result<Vec<MessageId>> {
        let mut tx = self.pool.begin().await?;
        let Some((packet,)): Option<(i64,)> =
            sqlx::query_as("SELECT packet_id FROM message WHERE radio_id = ? AND id = ?")
                .bind(radio)
                .bind(id)
                .fetch_optional(&mut *tx)
                .await?
        else {
            return Ok(Vec::new());
        };
        let reactions: Vec<(i64,)> = sqlx::query_as(
            "SELECT id FROM message WHERE radio_id = ? AND emoji = 1 AND reply_id = ? AND id != ?",
        )
        .bind(radio)
        .bind(packet)
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
        let forgotten: Vec<MessageId> = std::iter::once(id)
            .chain(reactions.into_iter().map(|(r,)| r))
            .collect();
        for gone in &forgotten {
            sqlx::query("DELETE FROM message WHERE id = ?")
                .bind(gone)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(forgotten)
    }

    /// A conversation's messages, oldest first: the newest `limit` of them,
    /// or those older than `before`.
    pub async fn messages(
        &self,
        radio: RadioId,
        peer: Peer,
        before: Option<MessageId>,
        limit: u32,
    ) -> Result<Vec<Message>> {
        self.messages_in(radio, peer, Span::Before(before), limit)
            .await
    }

    /// A conversation's messages, oldest first, in a span of it: `limit` of
    /// them before a message, after one, or around one, that one among them.
    pub async fn messages_in(
        &self,
        radio: RadioId,
        peer: Peer,
        span: Span,
        limit: u32,
    ) -> Result<Vec<Message>> {
        let rows = match span {
            Span::Before(before) => {
                let mut rows = self
                    .messages_page(radio, peer, before.unwrap_or(i64::MAX), false, limit)
                    .await?;
                rows.reverse();
                rows
            }
            Span::After(after) => self.messages_page(radio, peer, after, true, limit).await?,
            Span::Around(around) => {
                // The message itself and the older half, then the newer.
                let newer = limit / 2;
                let mut rows = self
                    .messages_page(radio, peer, around.saturating_add(1), false, limit - newer)
                    .await?;
                rows.reverse();
                if newer > 0 {
                    rows.extend(self.messages_page(radio, peer, around, true, newer).await?);
                }
                rows
            }
        };
        Ok(rows.into_iter().map(MessageRow::message).collect())
    }

    /// One page of a conversation from a message on, that one left out:
    /// newer ones oldest first, or older ones newest first.
    async fn messages_page(
        &self,
        radio: RadioId,
        peer: Peer,
        from: MessageId,
        newer: bool,
        limit: u32,
    ) -> Result<Vec<MessageRow>> {
        let mut query = sqlx::QueryBuilder::new("SELECT * FROM message_view WHERE ");
        push_peer(&mut query, radio, peer);
        if newer {
            query.push(" AND id > ").push_bind(from);
            query.push(" ORDER BY id LIMIT ").push_bind(limit);
        } else {
            query.push(" AND id < ").push_bind(from);
            query.push(" ORDER BY id DESC LIMIT ").push_bind(limit);
        }
        Ok(query.build_query_as().fetch_all(&self.pool).await?)
    }

    /// The messages a radio keeps whose text has every word looked for, the
    /// newest first or the most relevant: in any conversation it still has,
    /// or in some, or by one author. Reactions are left out. Words of three
    /// letters or more are looked up in the index, which minds neither case
    /// nor accents and ranks them; shorter ones, in the text itself, minding
    /// accents, with no rank: with only those, the newest first anyway.
    /// Nothing if no word is looked for.
    pub async fn search_messages(
        &self,
        radio: RadioId,
        search: &MessageSearch<'_>,
        page: SearchPage,
        limit: u32,
    ) -> Result<Vec<MessageHit>> {
        let words: Vec<&str> = search.text.split_whitespace().take(SEARCH_WORDS).collect();
        if words.is_empty() {
            return Ok(Vec::new());
        }
        let (indexed, short): (Vec<&str>, Vec<&str>) = words
            .into_iter()
            .partition(|word| word.chars().count() >= 3);
        let mut query = sqlx::QueryBuilder::new("SELECT v.* FROM message_view v");
        if !indexed.is_empty() {
            // Each word a phrase of its own, whatever it has in it; how well
            // each message has them, as the index ranks it.
            let phrases: Vec<String> = indexed
                .iter()
                .map(|word| format!("\"{}\"", word.replace('"', "\"\"")))
                .collect();
            query
                .push(" JOIN (SELECT rowid, rank FROM message_fts WHERE message_fts MATCH ")
                .push_bind(phrases.join(" AND "))
                .push(") f ON f.rowid = v.id");
        }
        query.push(" WHERE ");
        if search.peers.is_empty() {
            // A channel no longer on the radio is no conversation to go to.
            query.push("radio_id = ").push_bind(radio).push(
                " AND (channel_id IS NULL OR channel_id IN (
                    SELECT channel_id FROM channel_slot WHERE radio_id = ",
            );
            query.push_bind(radio).push("))");
        } else {
            query.push("(");
            for (i, peer) in search.peers.iter().enumerate() {
                if i > 0 {
                    query.push(" OR ");
                }
                query.push("(");
                push_peer(&mut query, radio, *peer);
                query.push(")");
            }
            query.push(")");
        }
        query.push(" AND emoji = 0");
        for word in short {
            query
                .push(" AND instr(lower(text), ")
                .push_bind(word.to_lowercase())
                .push(") > 0");
        }
        if let Some(author) = search.author {
            query
                .push(" AND coalesce(author_num, from_num) = ")
                .push_bind(i64::from(author));
        }
        if let Some(sender) = search.sender {
            query
                .push(" AND sender_name = ")
                .push_bind(sender.to_owned());
        }
        if let Some(before) = page.before {
            query.push(" AND v.id < ").push_bind(before);
        }
        match search.order {
            SearchOrder::Relevance if !indexed.is_empty() => {
                query.push(" ORDER BY f.rank, v.id DESC");
            }
            _ => {
                query.push(" ORDER BY v.id DESC");
            }
        }
        query.push(" LIMIT ").push_bind(limit);
        query.push(" OFFSET ").push_bind(page.offset);
        let rows: Vec<MessageRow> = query.build_query_as().fetch_all(&self.pool).await?;
        Ok(rows
            .into_iter()
            .map(|row| {
                let message = row.message();
                let peer = if message.to == BROADCAST {
                    Peer::Channel {
                        channel: message.channel,
                    }
                } else if message.outgoing {
                    Peer::Node { node: message.to }
                } else {
                    Peer::Node { node: message.from }
                };
                MessageHit { peer, message }
            })
            .collect())
    }

    /// Takes a radio's channels as just read: each slot's conversation is
    /// the channel's, wherever it was before, and through its name or key
    /// being changed where it is. Whether any slot has another now.
    /// Keeps a copy of a message heard, and the way it came; the message it
    /// is, as now kept, if it is.
    pub async fn add_route(
        &self,
        radio: RadioId,
        packet_id: u32,
        route: &RouteRow,
    ) -> Result<Option<Message>> {
        sqlx::query(
            "INSERT INTO message_route
                (radio_id, packet_id, packet_key, path, hash_size, flooded, snr, rssi,
                scope, at)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(radio)
        .bind(i64::from(packet_id))
        .bind(route.packet_key)
        .bind(&route.path)
        .bind(route.hash_size)
        .bind(route.flooded)
        .bind(route.snr)
        .bind(route.rssi)
        .bind(&route.scope)
        .bind(route.at)
        .execute(&self.pool)
        .await?;
        let size = usize::try_from(route.hash_size).unwrap_or(1).max(1);
        for hop in route.path.chunks(size) {
            sqlx::query(
                "INSERT INTO message_relay (radio_id, packet_id, hop, at) VALUES (?, ?, ?, ?)
                ON CONFLICT DO NOTHING",
            )
            .bind(radio)
            .bind(i64::from(packet_id))
            .bind(hop)
            .bind(route.at)
            .execute(&self.pool)
            .await?;
        }
        let row: Option<MessageRow> =
            sqlx::query_as("SELECT * FROM message_view WHERE radio_id = ? AND packet_id = ?")
                .bind(radio)
                .bind(i64::from(packet_id))
                .fetch_optional(&self.pool)
                .await?;
        Ok(row.map(MessageRow::message))
    }

    /// A radio's message by its packet id, as now kept.
    pub async fn message_by_packet(
        &self,
        radio: RadioId,
        packet_id: u32,
    ) -> Result<Option<Message>> {
        let row: Option<MessageRow> = sqlx::query_as(
            "SELECT * FROM message_view WHERE radio_id = ? AND packet_id = ? ORDER BY id DESC LIMIT 1",
        )
        .bind(radio)
        .bind(i64::from(packet_id))
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(MessageRow::message))
    }

    /// The password a radio logs in to a room with, if one is kept.
    pub async fn node_password(&self, radio: RadioId, node: u32) -> Result<Option<String>> {
        use base64::Engine;
        let row: Option<(String,)> =
            sqlx::query_as("SELECT password FROM node_password WHERE radio_id = ? AND node = ?")
                .bind(radio)
                .bind(i64::from(node))
                .fetch_optional(&self.pool)
                .await?;
        Ok(row.and_then(|(kept,)| {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(kept)
                .ok()?;
            String::from_utf8(bytes).ok()
        }))
    }

    /// Keeps the password a room took, for the next login; none forgets it.
    pub async fn set_node_password(
        &self,
        radio: RadioId,
        node: u32,
        password: Option<&str>,
    ) -> Result<()> {
        use base64::Engine;
        match password {
            Some(password) => {
                sqlx::query(
                    "INSERT INTO node_password (radio_id, node, password) VALUES (?, ?, ?)
                    ON CONFLICT (radio_id, node) DO UPDATE SET password = excluded.password",
                )
                .bind(radio)
                .bind(i64::from(node))
                .bind(base64::engine::general_purpose::STANDARD.encode(password))
                .execute(&self.pool)
                .await?;
            }
            None => {
                sqlx::query("DELETE FROM node_password WHERE radio_id = ? AND node = ?")
                    .bind(radio)
                    .bind(i64::from(node))
                    .execute(&self.pool)
                    .await?;
            }
        }
        Ok(())
    }

    /// A radio's message, as now kept.
    pub async fn radio_message(&self, radio: RadioId, id: MessageId) -> Result<Option<Message>> {
        let row: Option<MessageRow> =
            sqlx::query_as("SELECT * FROM message_view WHERE radio_id = ? AND id = ?")
                .bind(radio)
                .bind(id)
                .fetch_optional(&self.pool)
                .await?;
        Ok(row.map(MessageRow::message))
    }

    /// The copies of a message heard, the first first: none if there is no
    /// such message.
    pub async fn routes(&self, radio: RadioId, id: MessageId) -> Result<Option<Vec<RouteRow>>> {
        let packet: Option<(i64,)> =
            sqlx::query_as("SELECT packet_id FROM message WHERE radio_id = ? AND id = ?")
                .bind(radio)
                .bind(id)
                .fetch_optional(&self.pool)
                .await?;
        let Some((packet,)) = packet else {
            return Ok(None);
        };
        Ok(Some(
            sqlx::query_as(
                "SELECT packet_key, path, hash_size, flooded, snr, rssi, scope, at FROM message_route
                WHERE radio_id = ? AND packet_id = ? ORDER BY id",
            )
            .bind(radio)
            .bind(packet)
            .fetch_all(&self.pool)
            .await?,
        ))
    }

    /// The region each of a radio's channels floods in, by the channel: as
    /// meshctl keeps it, by its fingerprint.
    pub async fn channel_scopes(&self, radio: RadioId) -> Result<HashMap<Fingerprint, String>> {
        let rows: Vec<(Vec<u8>, String)> =
            sqlx::query_as("SELECT fingerprint, scope FROM channel_scope WHERE radio_id = ?")
                .bind(radio)
                .fetch_all(&self.pool)
                .await?;
        Ok(rows
            .into_iter()
            .filter_map(|(print, scope)| Some((print.try_into().ok()?, scope)))
            .collect())
    }

    /// Keeps the region a channel floods in, by its fingerprint, or none
    /// for the radio's default: for the channel itself, whichever slot it is
    /// in, or before it is in any.
    pub async fn set_channel_scope(
        &self,
        radio: RadioId,
        print: &Fingerprint,
        scope: Option<&str>,
    ) -> Result<()> {
        match scope {
            Some(scope) => {
                sqlx::query(
                    "INSERT INTO channel_scope (radio_id, fingerprint, scope) VALUES (?, ?, ?)
                    ON CONFLICT (radio_id, fingerprint) DO UPDATE SET scope = excluded.scope",
                )
                .bind(radio)
                .bind(print.as_slice())
                .bind(scope)
                .execute(&self.pool)
                .await?;
            }
            None => {
                sqlx::query("DELETE FROM channel_scope WHERE radio_id = ? AND fingerprint = ?")
                    .bind(radio)
                    .bind(print.as_slice())
                    .execute(&self.pool)
                    .await?;
            }
        }
        Ok(())
    }

    /// The regions added by hand to a MeshCore radio, as they were added.
    pub async fn manual_regions(&self, radio: RadioId) -> Result<Vec<String>> {
        let rows: Vec<(String,)> = sqlx::query_as(
            "SELECT name FROM meshcore_region WHERE radio_id = ? ORDER BY added_at, name",
        )
        .bind(radio)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|(name,)| name).collect())
    }

    /// Keeps the regions added by hand to a MeshCore radio as these: those
    /// there already keep when they were added, the others are added now.
    pub async fn set_manual_regions(
        &self,
        radio: RadioId,
        names: &[String],
        at: i64,
    ) -> Result<()> {
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let had: Vec<(String,)> =
            sqlx::query_as("SELECT name FROM meshcore_region WHERE radio_id = ?")
                .bind(radio)
                .fetch_all(&mut *tx)
                .await?;
        for (name,) in had.iter().filter(|(n,)| !names.contains(n)) {
            sqlx::query("DELETE FROM meshcore_region WHERE radio_id = ? AND name = ?")
                .bind(radio)
                .bind(name)
                .execute(&mut *tx)
                .await?;
        }
        // In the order given, a second apart, so that they read back in it.
        for (n, name) in names.iter().enumerate() {
            sqlx::query(
                "INSERT INTO meshcore_region (radio_id, name, added_at) VALUES (?, ?, ?)
                ON CONFLICT (radio_id, name) DO NOTHING",
            )
            .bind(radio)
            .bind(name)
            .bind(at + i64::try_from(n).unwrap_or(0))
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn follow_channels(&self, radio: RadioId, now: &[Slot], at: i64) -> Result<bool> {
        // Taken for writing from the start: it reads, then writes, and a
        // transaction that only then asks to write fails at once if another
        // is writing, instead of waiting its turn.
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let had: Vec<(i64, i64, Vec<u8>)> = sqlx::query_as(
            "SELECT s.slot, s.channel_id, c.fingerprint
            FROM channel_slot s JOIN channel c ON c.id = s.channel_id
            WHERE s.radio_id = ?",
        )
        .bind(radio)
        .fetch_all(&mut *tx)
        .await?;
        let had: Vec<(u32, i64, Fingerprint)> = had
            .into_iter()
            .filter_map(|(slot, id, print)| {
                Some((u32::try_from(slot).ok()?, id, print.try_into().ok()?))
            })
            .collect();
        let known: Vec<(Vec<u8>, i64)> =
            sqlx::query_as("SELECT fingerprint, id FROM channel WHERE radio_id = ?")
                .bind(radio)
                .fetch_all(&mut *tx)
                .await?;
        let known: HashMap<Fingerprint, i64> = known
            .into_iter()
            .filter_map(|(print, id)| Some((print.try_into().ok()?, id)))
            .collect();

        let mut ids: Vec<i64> = Vec::with_capacity(now.len());
        for (slot, chat) in now.iter().zip(assign(&had, now, &known)) {
            let id = match chat {
                Chat::Known(id) => {
                    sqlx::query("UPDATE channel SET name = ?, seen_at = ? WHERE id = ?")
                        .bind(&slot.name)
                        .bind(at)
                        .bind(id)
                        .execute(&mut *tx)
                        .await?;
                    id
                }
                Chat::Rekeyed(id) => {
                    sqlx::query(
                        "UPDATE channel SET fingerprint = ?, name = ?, seen_at = ? WHERE id = ?",
                    )
                    .bind(&slot.fingerprint[..])
                    .bind(&slot.name)
                    .bind(at)
                    .bind(id)
                    .execute(&mut *tx)
                    .await?;
                    id
                }
                Chat::SameAs(earlier) => ids[earlier],
                Chat::New => {
                    sqlx::query_scalar(
                        "INSERT INTO channel (radio_id, fingerprint, name, seen_at)
                    VALUES (?, ?, ?, ?) RETURNING id",
                    )
                    .bind(radio)
                    .bind(&slot.fingerprint[..])
                    .bind(&slot.name)
                    .bind(at)
                    .fetch_one(&mut *tx)
                    .await?
                }
            };
            ids.push(id);
        }

        sqlx::query("DELETE FROM channel_slot WHERE radio_id = ?")
            .bind(radio)
            .execute(&mut *tx)
            .await?;
        for (slot, id) in now.iter().zip(&ids) {
            sqlx::query("INSERT INTO channel_slot (radio_id, slot, channel_id) VALUES (?, ?, ?)")
                .bind(radio)
                .bind(i64::from(slot.index))
                .bind(id)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        let mut before: Vec<(u32, i64)> = had.iter().map(|(slot, id, _)| (*slot, *id)).collect();
        let mut after: Vec<(u32, i64)> = now.iter().map(|s| s.index).zip(ids).collect();
        before.sort_unstable();
        after.sort_unstable();
        Ok(before != after)
    }

    /// Forgets a conversation's messages, only here: a channel's heard
    /// through this radio, the channel staying on it; those exchanged with a
    /// node. False if the radio has no channel in that slot.
    pub async fn forget_conversation(&self, radio: RadioId, peer: Peer) -> Result<bool> {
        match peer {
            Peer::Channel { channel } => {
                let Some((channel_id,)): Option<(i64,)> = sqlx::query_as(
                    "SELECT channel_id FROM channel_slot WHERE radio_id = ? AND slot = ?",
                )
                .bind(radio)
                .bind(i64::from(channel))
                .fetch_optional(&self.pool)
                .await?
                else {
                    return Ok(false);
                };
                sqlx::query("DELETE FROM message WHERE radio_id = ? AND channel_id = ?")
                    .bind(radio)
                    .bind(channel_id)
                    .execute(&self.pool)
                    .await?;
            }
            Peer::Node { node } => {
                let node = i64::from(node);
                let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
                sqlx::query(
                    "DELETE FROM message WHERE radio_id = ? AND to_num != ?
                        AND (from_num = ? OR to_num = ?)",
                )
                .bind(radio)
                .bind(i64::from(BROADCAST))
                .bind(node)
                .bind(node)
                .execute(&mut *tx)
                .await?;
                sqlx::query("DELETE FROM conversation_read WHERE radio_id = ? AND node = ?")
                    .bind(radio)
                    .bind(node)
                    .execute(&mut *tx)
                    .await?;
                tx.commit().await?;
            }
        }
        Ok(true)
    }

    /// Forgets the conversation of the channel in a slot, with its messages;
    /// not one another slot has too, the very same channel twice.
    pub async fn forget_channel(&self, radio: RadioId, slot: u32) -> Result<()> {
        sqlx::query(
            "DELETE FROM channel WHERE id = (
                SELECT channel_id FROM channel_slot WHERE radio_id = ? AND slot = ?
            ) AND (SELECT count(*) FROM channel_slot WHERE channel_id = channel.id) = 1",
        )
        .bind(radio)
        .bind(i64::from(slot))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Forgets a channel's conversation, with its messages, by the channel
    /// itself: one taken off its slot, whether the slot was read again or
    /// not; not if another slot has the very same channel.
    pub async fn forget_channel_print(
        &self,
        radio: RadioId,
        print: &Fingerprint,
        slot: u32,
    ) -> Result<()> {
        sqlx::query(
            "DELETE FROM channel WHERE radio_id = ? AND fingerprint = ? AND NOT EXISTS (
                SELECT 1 FROM channel_slot s WHERE s.channel_id = channel.id AND s.slot != ?
            )",
        )
        .bind(radio)
        .bind(print.as_slice())
        .bind(i64::from(slot))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Every conversation that has messages, with the newest one in it.
    pub async fn conversations(&self, radio: RadioId) -> Result<Vec<Conversation>> {
        let rows: Vec<MessageRow> = sqlx::query_as(
            "SELECT * FROM message_view WHERE id IN (
                SELECT max(m.id) FROM message m
                JOIN channel_slot s ON s.channel_id = m.channel_id
                WHERE s.radio_id = ?
                GROUP BY m.channel_id
                UNION ALL
                SELECT max(id) FROM message WHERE radio_id = ? AND to_num != ?
                GROUP BY CASE WHEN outgoing = 1 THEN to_num ELSE from_num END
            ) ORDER BY id DESC",
        )
        .bind(radio)
        .bind(radio)
        .bind(i64::from(BROADCAST))
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(MessageRow::message)
            .map(|last| Conversation {
                peer: peer_of(&last),
                last: Some(last),
                unread: 0,
                read_up_to: None,
                muted: false,
            })
            .collect())
    }
}

/// Who a message was exchanged with.
pub fn peer_of(message: &Message) -> Peer {
    if message.to == BROADCAST {
        Peer::Channel {
            channel: message.channel,
        }
    } else if message.outgoing {
        Peer::Node { node: message.to }
    } else {
        Peer::Node { node: message.from }
    }
}

/// What became of a message sent, once answered.
#[derive(Debug, Clone, PartialEq)]
pub struct Answered {
    pub id: MessageId,
    pub status: MessageStatus,
    pub error: Option<String>,
    /// Got by someone through MQTT.
    pub via_mqtt: bool,
}

/// A message to keep, as heard or as sent.
#[derive(Debug, Clone, PartialEq)]
pub struct NewMessageRow {
    pub packet_id: u32,
    pub from: u32,
    pub sender_name: Option<String>,
    pub to: u32,
    pub channel: u32,
    pub text: String,
    pub at: i64,
    pub outgoing: bool,
    pub status: MessageStatus,
    pub reply_id: Option<u32>,
    pub emoji: bool,
    pub snr: Option<f32>,
    pub rssi: Option<i32>,
    pub hops_away: Option<u32>,
    pub via_mqtt: bool,
    /// The region it went flooded in.
    pub scope: Option<String>,
    /// When its sender says it sent it, by its clock.
    pub sent_at: Option<i64>,
    /// Who wrote it, for a room's post: its author's node.
    pub author: Option<u32>,
    /// Where its sender is, for a position.
    pub position: Option<meshctl_api::Position>,
}

/// A packet as kept, with one radio's hearing of it.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct PacketRow {
    /// The hearing's id.
    pub id: SightingId,
    pub packet_id: i64,
    pub from_num: i64,
    pub to_num: i64,
    pub channel: i64,
    pub portnum: Option<i32>,
    pub payload: Vec<u8>,
    pub request_id: Option<i64>,
    pub reply_id: Option<i64>,
    pub want_response: bool,
    pub pki: bool,
    pub at: i64,
    pub snr: Option<f32>,
    pub rssi: Option<i32>,
    pub hop_limit: i64,
    pub hop_start: i64,
    pub relay_node: Option<i64>,
    pub via_mqtt: bool,
}

#[derive(sqlx::FromRow)]
struct MessageRow {
    id: i64,
    packet_id: i64,
    from_num: i64,
    sender_name: Option<String>,
    to_num: i64,
    channel: i64,
    text: String,
    at: i64,
    outgoing: bool,
    status: String,
    error: Option<String>,
    reply_id: Option<i64>,
    emoji: bool,
    snr: Option<f32>,
    rssi: Option<i32>,
    hops_away: Option<i64>,
    via_mqtt: bool,
    scope: Option<String>,
    heard: i64,
    sent_at: Option<i64>,
    repeaters: i64,
    author_num: Option<i64>,
    latitude: Option<f64>,
    longitude: Option<f64>,
    altitude: Option<i32>,
    radius: Option<i64>,
}

impl MessageRow {
    fn message(self) -> Message {
        Message {
            id: self.id,
            packet_id: u32_from(self.packet_id),
            from: u32_from(self.from_num),
            sender_name: self.sender_name,
            to: u32_from(self.to_num),
            channel: u32_from(self.channel),
            text: self.text,
            at: self.at,
            outgoing: self.outgoing,
            status: status_from(&self.status),
            error: self.error,
            reply_id: self.reply_id.map(u32_from),
            emoji: self.emoji,
            snr: self.snr,
            rssi: self.rssi,
            hops_away: self.hops_away.map(u32_from),
            via_mqtt: self.via_mqtt,
            scope: self.scope,
            heard: u32::try_from(self.heard).unwrap_or(0),
            sent_at: self.sent_at,
            repeaters: u32::try_from(self.repeaters).unwrap_or(0),
            author: self.author_num.map(u32_from),
            position: self
                .latitude
                .zip(self.longitude)
                .map(|(latitude, longitude)| meshctl_api::Position {
                    latitude,
                    longitude,
                    altitude: self.altitude,
                    radius: self.radius.and_then(|r| u32::try_from(r).ok()),
                    source: None,
                }),
        }
    }
}

/// A copy of a message heard, as kept.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct RouteRow {
    /// The packet it is a copy of, by its key; none if kept before that was.
    pub packet_key: Option<i64>,
    pub path: Vec<u8>,
    pub hash_size: i64,
    pub flooded: bool,
    pub snr: Option<f32>,
    pub rssi: Option<i32>,
    pub scope: Option<String>,
    pub at: i64,
}

fn status_name(status: MessageStatus) -> &'static str {
    match status {
        MessageStatus::Received => "received",
        MessageStatus::Queued => "queued",
        MessageStatus::Sending => "sending",
        MessageStatus::Sent => "sent",
        MessageStatus::Delivered => "delivered",
        MessageStatus::Failed => "failed",
    }
}

fn status_from(name: &str) -> MessageStatus {
    match name {
        "queued" => MessageStatus::Queued,
        "sending" => MessageStatus::Sending,
        "sent" => MessageStatus::Sent,
        "delivered" => MessageStatus::Delivered,
        "failed" => MessageStatus::Failed,
        _ => MessageStatus::Received,
    }
}

/// The conversation of the channel in a slot: if the slot is not known yet,
/// one of its own, known by the slot alone until the radio says which
/// channel it has.
async fn chat_of_slot(
    tx: &mut SqliteConnection,
    radio: RadioId,
    slot: u32,
    at: i64,
) -> Result<i64> {
    let known: Option<i64> =
        sqlx::query_scalar("SELECT channel_id FROM channel_slot WHERE radio_id = ? AND slot = ?")
            .bind(radio)
            .bind(i64::from(slot))
            .fetch_optional(&mut *tx)
            .await?;
    if let Some(id) = known {
        return Ok(id);
    }
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO channel (radio_id, fingerprint, name, seen_at) VALUES (?, ?, '', ?)
        ON CONFLICT (radio_id, fingerprint) DO UPDATE SET seen_at = excluded.seen_at
        RETURNING id",
    )
    .bind(radio)
    .bind(&provisional(slot)[..])
    .bind(at)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO channel_slot (radio_id, slot, channel_id) VALUES (?, ?, ?)")
        .bind(radio)
        .bind(i64::from(slot))
        .bind(id)
        .execute(&mut *tx)
        .await?;
    Ok(id)
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// How many emojis' uses are kept: the most used, beyond those shown.
const EMOJIS_KEPT: usize = 64;

/// How often an emoji was picked, and when last.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct EmojiUse {
    emoji: String,
    count: u32,
    last: i64,
}

/// The most used first; among as used, the latest.
fn sort_uses(uses: &mut [EmojiUse]) {
    uses.sort_by(|a, b| b.count.cmp(&a.count).then(b.last.cmp(&a.last)));
}

fn ranked(mut uses: Vec<EmojiUse>) -> Vec<String> {
    sort_uses(&mut uses);
    uses.into_iter().map(|u| u.emoji).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use meshctl_api::{BatteryShown, Chemistry, Power};

    fn home() -> RadioSettings {
        RadioSettings {
            name: "Home".into(),
            kind: RadioKind::Meshtastic,
            address: "192.168.1.10:4403".into(),
            enabled: true,
            shown: true,
            badge: Default::default(),
        }
    }

    #[tokio::test]
    async fn every_foreign_key_has_an_index() {
        // Without one, removing what it points at reads the whole table once
        // per row removed: removing a radio took minutes on a phone.
        let store = Store::in_memory().await;
        let bare: Vec<(String, String)> = sqlx::query_as(
            r#"SELECT m.name, f."from" FROM sqlite_master m
                JOIN pragma_foreign_key_list(m.name) f
            WHERE m.type = 'table'
                AND NOT EXISTS (
                    SELECT 1 FROM pragma_index_list(m.name) i
                        JOIN pragma_index_info(i.name) c
                    WHERE c.seqno = 0 AND c.name = f."from")
                AND NOT EXISTS (
                    SELECT 1 FROM pragma_table_info(m.name) t
                    WHERE t.name = f."from" AND t.pk = 1)"#,
        )
        .fetch_all(&store.pool)
        .await
        .unwrap();
        assert!(bare.is_empty(), "foreign keys with no index: {bare:?}");
    }

    #[tokio::test]
    async fn emojis_rank_by_use_then_by_the_latest() {
        let store = Store::in_memory().await;
        assert!(store.emojis().await.unwrap().is_empty());
        store.use_emoji("👍", 10).await.unwrap();
        store.use_emoji("❤️", 20).await.unwrap();
        store.use_emoji("👍", 30).await.unwrap();
        store.use_emoji("😂", 40).await.unwrap();
        // 👍 twice; ❤️ and 😂 once, 😂 the latest.
        assert_eq!(store.emojis().await.unwrap(), ["👍", "😂", "❤️"]);
        // Kept apart from the interface's preferences.
        assert_eq!(store.preferences().await.unwrap(), Preferences::default());
    }

    #[tokio::test]
    async fn preferences_are_kept() {
        let store = Store::in_memory().await;
        assert_eq!(store.preferences().await.unwrap(), Preferences::default());

        let dark = Preferences {
            theme: meshctl_api::Theme::Dark,
            language: Some(meshctl_api::Language::Es),
            ..Default::default()
        };
        store.set_preferences(&dark).await.unwrap();
        store.set_preferences(&dark).await.unwrap();
        assert_eq!(store.preferences().await.unwrap(), dark);

        // A newer meshctl's, which this one cannot read.
        sqlx::query("UPDATE preference SET value = '{\"theme\":\"sepia\"}'")
            .execute(&store.pool)
            .await
            .unwrap();
        assert_eq!(store.preferences().await.unwrap(), Preferences::default());
    }

    #[tokio::test]
    async fn radios_come_and_go() {
        let store = Store::in_memory().await;
        assert!(store.radios().await.unwrap().is_empty());

        let added = store.add_radio(&home()).await.unwrap();
        assert_eq!(store.radios().await.unwrap(), vec![added.clone()]);

        let mut changed = home();
        changed.enabled = false;
        assert!(store.update_radio(added.id, &changed).await.unwrap());
        assert!(
            !store
                .radio(added.id)
                .await
                .unwrap()
                .unwrap()
                .settings
                .enabled
        );

        // How its button looks, and whether it is shown, are kept too.
        changed.shown = false;
        changed.badge = Badge {
            color: Some("#f0a63a".into()),
            content: meshctl_api::BadgeContent::Emoji {
                emoji: "📡".into()
            },
        };
        assert!(store.update_radio(added.id, &changed).await.unwrap());
        let kept = store.radio(added.id).await.unwrap().unwrap();
        assert_eq!(kept.settings, changed);
        // Back to the button every radio has, nothing is kept of it.
        changed.badge = Badge::default();
        assert!(store.update_radio(added.id, &changed).await.unwrap());
        let badge: Option<String> = sqlx::query_scalar("SELECT badge FROM radio WHERE id = ?")
            .bind(added.id)
            .fetch_one(&store.pool)
            .await
            .unwrap();
        assert!(badge.is_none());

        // Where its map was left, from never to somewhere.
        assert_eq!(store.map_view(added.id).await.unwrap(), Some(None));
        let view = MapView {
            south: 43.2,
            west: -8.7,
            north: 43.5,
            east: -8.1,
        };
        assert!(store.set_map_view(added.id, &view).await.unwrap());
        assert_eq!(store.map_view(added.id).await.unwrap(), Some(Some(view)));
        assert!(!store.set_map_view(999, &view).await.unwrap());
        assert_eq!(store.map_view(999).await.unwrap(), None);

        assert!(store.remove_radio(added.id).await.unwrap());
        assert!(!store.remove_radio(added.id).await.unwrap());
        assert!(store.radio(added.id).await.unwrap().is_none());
    }

    fn node(num: u32, name: &str) -> Node {
        Node {
            num,
            user: Some(User {
                long_name: name.into(),
                short_name: name[..2].into(),
                hw_model: "HELTEC_V3".into(),
                role: "CLIENT".into(),
                public_key: vec![7; 32],
                licensed: false,
                unmessagable: true,
            }),
            position: Some(Position {
                latitude: 43.36,
                longitude: -8.41,
                altitude: Some(12),
                radius: Some(2918),
                source: Some(PositionSource::Manual),
            }),
            last_heard: Some(1_795_000_000),
            snr: Some(6.5),
            rssi: Some(-90),
            hops_away: Some(2),
            advert_hops: None,
            route: None,
            via_mqtt: false,
            favorite: true,
            ignored: true,
            muted: true,
            battery_level: Some(101),
            voltage: Some(4.2),
            channel_utilization: Some(12.5),
            on_radio: None,
            status: None,
            status_at: None,
        }
    }

    fn local(num: u32) -> LocalNode {
        LocalNode {
            num,
            firmware_version: Some("2.8.2".into()),
            hw_model: Some("HELTEC_V3".into()),
            role: Some("CLIENT_BASE".into()),
            region: Some("EU_868".into()),
            modem_preset: Some("LONG_FAST".into()),
            hop_limit: None,
        }
    }

    #[tokio::test]
    async fn regions_by_hand_keep_their_order_and_go_with_the_radio() {
        let store = Store::in_memory().await;
        let radio = store.add_radio(&home()).await.unwrap().id;
        let names = |n: &[&str]| n.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
        assert!(store.manual_regions(radio).await.unwrap().is_empty());
        store
            .set_manual_regions(radio, &names(&["ourense", "lugo"]), 100)
            .await
            .unwrap();
        assert_eq!(
            store.manual_regions(radio).await.unwrap(),
            names(&["ourense", "lugo"])
        );
        // Those kept keep their place; the new go after.
        store
            .set_manual_regions(radio, &names(&["aaa", "lugo"]), 200)
            .await
            .unwrap();
        assert_eq!(
            store.manual_regions(radio).await.unwrap(),
            names(&["lugo", "aaa"])
        );
        assert!(store.remove_radio(radio).await.unwrap());
        assert!(store.manual_regions(radio).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn what_a_radio_knew_comes_back() {
        let store = Store::in_memory().await;
        let radio = store.add_radio(&home()).await.unwrap().id;
        // One numbered above i32::MAX, as plenty of nodes are.
        let nodes = [node(0x9000_0001, "Faro"), node(7, "Casa")];

        store
            .save_sync(radio, Some(&local(7)), &nodes, 1234)
            .await
            .unwrap();
        let mut changed = node(7, "Casa");
        changed.battery_level = Some(55);
        store.save_node(radio, &changed).await.unwrap();

        assert_eq!(store.local(radio).await.unwrap(), Some(local(7)));
        assert_eq!(
            store.radio(radio).await.unwrap().unwrap().last_connected,
            Some(1234)
        );
        let mut back = store.nodes(radio).await.unwrap();
        back.sort_by_key(|n| n.num);
        assert_eq!(back, vec![changed, nodes[0].clone()]);
    }

    #[tokio::test]
    async fn a_new_node_behind_the_radio_keeps_what_the_old_one_knew() {
        let store = Store::in_memory().await;
        let radio = store.add_radio(&home()).await.unwrap().id;
        store
            .save_sync(radio, Some(&local(7)), &[node(1, "Faro")], 1)
            .await
            .unwrap();
        store
            .save_sync(radio, Some(&local(8)), &[node(2, "Mar")], 2)
            .await
            .unwrap();
        let mut nums: Vec<_> = store
            .nodes(radio)
            .await
            .unwrap()
            .iter()
            .map(|n| n.num)
            .collect();
        nums.sort_unstable();
        assert_eq!(nums, [1, 2]);
        assert_eq!(store.local(radio).await.unwrap().unwrap().num, 8);
    }

    #[tokio::test]
    async fn removing_a_radio_forgets_its_mesh() {
        let store = Store::in_memory().await;
        let radio = store.add_radio(&home()).await.unwrap().id;
        store.save_node(radio, &node(1, "Faro")).await.unwrap();
        store.remove_radio(radio).await.unwrap();
        let left: i64 = sqlx::query_scalar("SELECT count(*) FROM node")
            .fetch_one(&store.pool)
            .await
            .unwrap();
        assert_eq!(left, 0);
    }

    #[tokio::test]
    async fn each_radio_keeps_its_nodes_on_the_map() {
        let store = Store::in_memory().await;
        let one = store.add_radio(&home()).await.unwrap().id;
        let other = store.add_radio(&home()).await.unwrap().id;
        assert!(store.set_map_max_age(one, Some(86_400)).await.unwrap());
        assert_eq!(
            store.radio(one).await.unwrap().unwrap().map_max_age,
            Some(86_400)
        );
        assert_eq!(store.radio(other).await.unwrap().unwrap().map_max_age, None);
        assert!(store.set_map_max_age(one, None).await.unwrap());
        assert_eq!(store.radio(one).await.unwrap().unwrap().map_max_age, None);
        assert!(!store.set_map_max_age(999, None).await.unwrap());
    }

    #[tokio::test]
    async fn a_node_forgotten_leaves_the_tracks_drawn() {
        let store = Store::in_memory().await;
        let one = store.add_radio(&home()).await.unwrap().id;
        let other = store.add_radio(&home()).await.unwrap().id;
        let tracks = |radio| {
            let store = &store;
            async move { store.radio(radio).await.unwrap().unwrap().map_tracks }
        };
        assert!(store.set_map_tracks(one, &[9, 5]).await.unwrap());
        assert!(store.set_map_tracks(other, &[9]).await.unwrap());
        // One with no track drawn changes nothing.
        assert!(!store.remove_node(one, 7).await.unwrap());
        assert!(store.remove_node(one, 9).await.unwrap());
        assert_eq!(tracks(one).await, vec![5]);
        // Another radio's are its own.
        assert_eq!(tracks(other).await, vec![9]);
        assert!(store.remove_node(one, 5).await.unwrap());
        assert!(tracks(one).await.is_empty());
        assert!(!store.remove_node(one, 5).await.unwrap());
    }

    #[tokio::test]
    async fn each_radio_keeps_its_battery_settings() {
        let store = Store::in_memory().await;
        let one = store.add_radio(&home()).await.unwrap().id;
        let other = store.add_radio(&home()).await.unwrap().id;
        let store = &store;
        let battery = |id| async move { store.radio(id).await.unwrap().unwrap().battery };
        assert_eq!(battery(one).await, BatterySettings::default());
        let plugged = BatterySettings {
            shown: BatteryShown::BatteryOnly,
            power: Power::Plugged,
            chemistry: Chemistry::Lifepo4,
        };
        assert!(store.set_battery(one, plugged).await.unwrap());
        assert_eq!(battery(one).await, plugged);
        assert_eq!(battery(other).await, BatterySettings::default());
        // As the API names them, kept.
        assert_eq!(name_of(BatteryShown::BatteryAndPlug), "battery_and_plug");
        assert_eq!(from_name::<Chemistry>("lifepo4"), Some(Chemistry::Lifepo4));
        assert_eq!(from_name::<Power>("solar"), None);
        assert!(!store.set_battery(999, plugged).await.unwrap());
    }

    #[tokio::test]
    async fn each_radio_keeps_whether_it_is_told_where_the_device_is() {
        let store = Store::in_memory().await;
        let one = store.add_radio(&home()).await.unwrap().id;
        let other = store.add_radio(&home()).await.unwrap().id;
        assert!(!store.radio(one).await.unwrap().unwrap().share_location);
        assert!(store.set_share_location(one, true).await.unwrap());
        assert!(store.radio(one).await.unwrap().unwrap().share_location);
        assert!(!store.radio(other).await.unwrap().unwrap().share_location);
        assert!(!store.set_share_location(999, true).await.unwrap());
    }

    #[tokio::test]
    async fn each_radio_keeps_whether_its_brokers_certificate_is_checked() {
        let store = Store::in_memory().await;
        let one = store.add_radio(&home()).await.unwrap().id;
        let other = store.add_radio(&home()).await.unwrap().id;
        assert!(store.radio(one).await.unwrap().unwrap().mqtt_verify);
        assert!(store.set_mqtt_verify(one, false).await.unwrap());
        assert!(!store.radio(one).await.unwrap().unwrap().mqtt_verify);
        assert!(store.radio(other).await.unwrap().unwrap().mqtt_verify);
        assert!(!store.set_mqtt_verify(999, false).await.unwrap());
    }

    #[tokio::test]
    async fn forgetting_a_conversation_leaves_the_others() {
        let store = Store::in_memory().await;
        let radio = store.add_radio(&home()).await.unwrap().id;
        for message in [
            text(1, 9, 7, false),
            text(2, 7, 9, true),
            text(3, 5, 7, false),
            text(4, 9, BROADCAST, false),
        ] {
            store.add_message(radio, &message).await.unwrap();
        }
        assert!(
            store
                .forget_conversation(radio, Peer::Node { node: 9 })
                .await
                .unwrap()
        );
        let left: i64 = sqlx::query_scalar("SELECT count(*) FROM message")
            .fetch_one(&store.pool)
            .await
            .unwrap();
        // The other node's, and what it said on a channel.
        assert_eq!(left, 2);
        // A slot with no channel has nothing to forget.
        assert!(
            !store
                .forget_conversation(radio, Peer::Channel { channel: 6 })
                .await
                .unwrap()
        );
    }

    #[tokio::test]
    async fn forgetting_a_node_leaves_its_channel_messages_and_the_rest() {
        let store = Store::in_memory().await;
        let radio = store.add_radio(&home()).await.unwrap().id;
        store.save_node(radio, &node(9, "Faro")).await.unwrap();
        store.save_node(radio, &node(5, "Otro")).await.unwrap();
        // Its conversation with the radio (7), and a message on a channel.
        store
            .add_message(radio, &text(1, 9, 7, false))
            .await
            .unwrap();
        store
            .add_message(radio, &text(2, 7, 9, true))
            .await
            .unwrap();
        store
            .add_message(radio, &text(3, 9, BROADCAST, false))
            .await
            .unwrap();
        store
            .add_message(radio, &text(4, 5, 7, false))
            .await
            .unwrap();
        // What it was asked, the routes traced to it, and what it sent.
        store
            .add_request(radio, 9, meshctl_api::RequestKind::Position, 0, 10, 100)
            .await
            .unwrap();
        let trace = meshctl_api::RequestKind::Traceroute;
        store
            .add_request(radio, 9, trace, 0, 11, 100)
            .await
            .unwrap();
        store
            .add_request(radio, 5, trace, 0, 12, 100)
            .await
            .unwrap();
        let heard = |packet_id: u32, from: u32| Heard {
            packet_id,
            from,
            to: BROADCAST,
            channel: 0,
            portnum: Some(67),
            payload: Vec::new(),
            request_id: None,
            reply_id: None,
            want_response: false,
            pki: false,
            at: 100,
            snr: None,
            rssi: None,
            hop_limit: 3,
            hop_start: 3,
            relay_node: None,
            via_mqtt: false,
        };
        store.add_packet(radio, &heard(20, 9)).await.unwrap();
        store.add_packet(radio, &heard(21, 5)).await.unwrap();

        store.remove_node(radio, 9).await.unwrap();
        store.forget_node(radio, 9).await.unwrap();

        let count = |sql: &'static str| {
            let pool = store.pool.clone();
            async move {
                sqlx::query_scalar::<_, i64>(sql)
                    .fetch_one(&pool)
                    .await
                    .unwrap()
            }
        };
        assert_eq!(count("SELECT count(*) FROM node WHERE num = 9").await, 0);
        assert_eq!(count("SELECT count(*) FROM node").await, 1);
        // Its channel message and the other node's stay.
        assert_eq!(count("SELECT count(*) FROM message").await, 2);
        // The route traced to the other node stays.
        assert_eq!(count("SELECT count(*) FROM request").await, 1);
        assert_eq!(count("SELECT count(*) FROM packet").await, 1);
        assert_eq!(count("SELECT count(*) FROM packet_seen").await, 1);
    }

    #[tokio::test]
    async fn a_messages_routes_are_kept_whether_it_came_first_or_not() {
        let store = Store::in_memory().await;
        let radio = store.add_radio(&home()).await.unwrap().id;
        let route = |path: Vec<u8>, scope: Option<&str>| RouteRow {
            packet_key: Some(1),
            path,
            hash_size: 2,
            flooded: true,
            snr: Some(6.0),
            rssi: Some(-92),
            scope: scope.map(str::to_owned),
            at: 10,
        };
        // A copy before its message: nothing to tell of yet.
        assert!(
            store
                .add_route(
                    radio,
                    9,
                    &route(vec![0x52, 0x59, 0x55, 0x5c], Some("galicia"))
                )
                .await
                .unwrap()
                .is_none()
        );
        let kept = store
            .add_message(radio, &text(9, 5, BROADCAST, false))
            .await
            .unwrap()
            .unwrap();
        assert_eq!((kept.heard, kept.scope.as_deref()), (1, Some("galicia")));
        // Another, after: the message as it is now.
        let told = store
            .add_route(radio, 9, &route(vec![0x55, 0x5c], None))
            .await
            .unwrap()
            .unwrap();
        assert_eq!((told.id, told.heard), (kept.id, 2));
        // Two copies, two repeaters: one of them on both.
        assert_eq!(told.repeaters, 2);
        let routes = store.routes(radio, kept.id).await.unwrap().unwrap();
        assert_eq!(routes.len(), 2);
        assert_eq!(routes[0].path, [0x52, 0x59, 0x55, 0x5c]);
        assert_eq!(store.routes(radio, kept.id + 1).await.unwrap(), None);
    }

    #[tokio::test]
    async fn a_channels_region_is_kept_by_the_channel() {
        let store = Store::in_memory().await;
        let radio = store.add_radio(&home()).await.unwrap().id;
        let galicia = crate::channels::fingerprint("galicia", &[1; 16]);
        let casa = crate::channels::fingerprint("Casa", &[2; 16]);
        store
            .set_channel_scope(radio, &galicia, Some("galicia"))
            .await
            .unwrap();
        store
            .set_channel_scope(radio, &casa, Some("*"))
            .await
            .unwrap();
        // Changed, then taken away: the radio's default again.
        store
            .set_channel_scope(radio, &galicia, Some("europe"))
            .await
            .unwrap();
        store.set_channel_scope(radio, &casa, None).await.unwrap();
        let scopes = store.channel_scopes(radio).await.unwrap();
        assert_eq!(scopes.len(), 1);
        assert_eq!(scopes.get(&galicia).map(String::as_str), Some("europe"));
        // No channel is made of it: no conversation either.
        let channels: i64 = sqlx::query_scalar("SELECT count(*) FROM channel")
            .fetch_one(&store.pool)
            .await
            .unwrap();
        assert_eq!(channels, 0);
    }

    fn text(packet_id: u32, from: u32, to: u32, outgoing: bool) -> NewMessageRow {
        NewMessageRow {
            packet_id,
            from,
            sender_name: None,
            to,
            channel: 0,
            text: format!("#{packet_id}"),
            at: i64::from(packet_id),
            outgoing,
            status: if outgoing {
                MessageStatus::Sending
            } else {
                MessageStatus::Received
            },
            reply_id: None,
            emoji: false,
            snr: None,
            rssi: None,
            hops_away: None,
            via_mqtt: false,
            scope: None,
            sent_at: None,
            author: None,
            position: None,
        }
    }

    #[tokio::test]
    async fn a_position_is_kept_among_the_messages() {
        let store = Store::in_memory().await;
        let radio = store.add_radio(&home()).await.unwrap().id;
        let at = meshctl_api::Position {
            latitude: 43.384_832,
            longitude: -8.414_822,
            altitude: Some(54),
            radius: Some(2918),
            source: None,
        };
        let kept = store
            .add_message(
                radio,
                &NewMessageRow {
                    text: String::new(),
                    position: Some(at),
                    ..text(1, 7, 9, true)
                },
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(kept.position, Some(at));
        assert_eq!(kept.text, "");
        // A text has none.
        let plain = store
            .add_message(radio, &text(2, 7, 9, true))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(plain.position, None);
    }

    #[tokio::test]
    async fn a_direct_message_is_in_a_region_once_it_floods() {
        let store = Store::in_memory().await;
        let radio = store.add_radio(&home()).await.unwrap().id;
        let kept = store
            .add_message(radio, &text(1, 7, 9, true))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(kept.scope, None);
        let flooded = store
            .set_message_scope(kept.id, "galicia")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(flooded.scope.as_deref(), Some("galicia"));
        assert_eq!(flooded.status, kept.status);
        assert!(
            store
                .set_message_scope(kept.id + 1, "galicia")
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn a_silenced_conversation_is_not_unread_among_the_radios() {
        let store = Store::in_memory().await;
        let radio = store.add_radio(&home()).await.unwrap().id;
        let channel = Peer::Channel { channel: 0 };
        let node = Peer::Node { node: 9 };
        // One on the channel, two from the node.
        store
            .add_message(radio, &text(1, 5, BROADCAST, false))
            .await
            .unwrap();
        store
            .add_message(radio, &text(2, 9, 7, false))
            .await
            .unwrap();
        store
            .add_message(radio, &text(3, 9, 7, false))
            .await
            .unwrap();
        assert_eq!(store.unread(radio).await.unwrap(), 3);

        assert!(store.set_muted(radio, node, true).await.unwrap());
        // Twice is once.
        assert!(store.set_muted(radio, node, true).await.unwrap());
        assert!(store.muted(radio, node).await.unwrap());
        assert!(!store.muted(radio, channel).await.unwrap());
        assert_eq!(store.unread(radio).await.unwrap(), 1);
        // Its own count stays, for when it is opened.
        assert_eq!(store.read_state(radio, node).await.unwrap().1, 2);

        assert!(store.set_muted(radio, channel, true).await.unwrap());
        assert_eq!(store.unread(radio).await.unwrap(), 0);
        assert!(store.set_muted(radio, channel, false).await.unwrap());
        assert_eq!(store.unread(radio).await.unwrap(), 1);
        // A slot with no channel cannot be.
        assert!(
            !store
                .set_muted(radio, Peer::Channel { channel: 5 }, true)
                .await
                .unwrap()
        );
        // Forgotten with the node.
        store.forget_node(radio, 9).await.unwrap();
        assert!(!store.muted(radio, node).await.unwrap());
    }

    #[tokio::test]
    async fn conversations_are_read_on_and_never_back() {
        let store = Store::in_memory().await;
        let radio = store.add_radio(&home()).await.unwrap().id;
        let kept = |row: NewMessageRow| {
            let store = &store;
            async move { store.add_message(radio, &row).await.unwrap().unwrap().id }
        };
        let channel = Peer::Channel { channel: 0 };
        let node = Peer::Node { node: 9 };
        // On the channel: two from others, one ours, one reaction.
        let first = kept(text(1, 9, BROADCAST, false)).await;
        kept(text(2, 5, BROADCAST, false)).await;
        kept(text(3, 7, BROADCAST, true)).await;
        kept(NewMessageRow {
            emoji: true,
            reply_id: Some(3),
            ..text(4, 9, BROADCAST, false)
        })
        .await;
        // From the node, directly: one.
        let direct = kept(text(5, 9, 7, false)).await;

        assert_eq!(store.read_state(radio, channel).await.unwrap(), (None, 2));
        assert_eq!(store.read_state(radio, node).await.unwrap(), (None, 1));
        assert_eq!(
            store.mark_read(radio, channel, first).await.unwrap(),
            Some(first)
        );
        assert_eq!(
            store.read_state(radio, channel).await.unwrap(),
            (Some(first), 1)
        );
        // Not back.
        assert_eq!(
            store.mark_read(radio, channel, first - 1).await.unwrap(),
            Some(first)
        );
        assert_eq!(
            store.mark_read(radio, node, direct).await.unwrap(),
            Some(direct)
        );
        assert_eq!(
            store.read_state(radio, node).await.unwrap(),
            (Some(direct), 0)
        );
        // The channel is unread still, each conversation on its own; and
        // the radio, all of them.
        assert_eq!(store.read_state(radio, channel).await.unwrap().1, 1);
        assert_eq!(store.unread(radio).await.unwrap(), 1);
        // A slot with no channel cannot be read.
        assert_eq!(
            store
                .mark_read(radio, Peer::Channel { channel: 5 }, first)
                .await
                .unwrap(),
            None
        );
    }

    #[tokio::test]
    async fn a_message_forgotten_takes_its_reactions_and_nothing_else() {
        let store = Store::in_memory().await;
        let radio = store.add_radio(&home()).await.unwrap().id;
        let kept = |row: &NewMessageRow| {
            let row = row.clone();
            let store = &store;
            async move { store.add_message(radio, &row).await.unwrap().unwrap().id }
        };
        let message = kept(&text(1, 9, BROADCAST, false)).await;
        let other = kept(&text(2, 9, BROADCAST, false)).await;
        let reaction = |packet_id: u32, to: u32| NewMessageRow {
            text: "👍".into(),
            reply_id: Some(to),
            emoji: true,
            ..text(packet_id, 5, BROADCAST, false)
        };
        let to_it = kept(&reaction(3, 1)).await;
        let to_other = kept(&reaction(4, 2)).await;
        // A reply to it is a message of its own: it stays.
        let reply = kept(&NewMessageRow {
            reply_id: Some(1),
            ..text(5, 5, BROADCAST, false)
        })
        .await;

        assert_eq!(
            store.forget_message(radio, message).await.unwrap(),
            [message, to_it]
        );
        assert!(
            store
                .forget_message(radio, message)
                .await
                .unwrap()
                .is_empty()
        );
        let left: Vec<MessageId> = store
            .messages(radio, Peer::Channel { channel: 0 }, None, 50)
            .await
            .unwrap()
            .into_iter()
            .map(|m| m.id)
            .collect();
        assert_eq!(left, [other, to_other, reply]);
    }

    #[tokio::test]
    async fn a_message_replayed_is_kept_once() {
        let store = Store::in_memory().await;
        let radio = store.add_radio(&home()).await.unwrap().id;
        let heard = text(1, 9, BROADCAST, false);
        assert!(store.add_message(radio, &heard).await.unwrap().is_some());
        assert!(store.add_message(radio, &heard).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn answers_move_a_message_along() {
        let store = Store::in_memory().await;
        let radio = store.add_radio(&home()).await.unwrap().id;
        store
            .add_message(radio, &text(1, 7, 9, true))
            .await
            .unwrap();
        store
            .add_message(radio, &text(2, 7, 9, true))
            .await
            .unwrap();
        let status = async |packet, from, error| {
            let answered = store
                .ack(radio, packet, from, error, AckWay::Air)
                .await
                .unwrap()
                .unwrap();
            (answered.status, answered.error)
        };

        // Heard relayed by the radio itself, then acknowledged by node 9.
        assert_eq!(status(1, 7, None).await.0, MessageStatus::Sent);
        assert_eq!(status(1, 9, None).await.0, MessageStatus::Delivered);
        // A late answer does not take it back.
        assert_eq!(
            status(1, 7, Some("MAX_RETRANSMIT")).await.0,
            MessageStatus::Delivered
        );

        let (failed, error) = status(2, 7, Some("MAX_RETRANSMIT")).await;
        assert_eq!(failed, MessageStatus::Failed);
        assert_eq!(error.as_deref(), Some("MAX_RETRANSMIT"));

        assert!(
            store
                .ack(radio, 3, 7, None, AckWay::Air)
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn a_channel_copy_back_through_mqtt_is_no_radio() {
        let store = Store::in_memory().await;
        let radio = store.add_radio(&home()).await.unwrap().id;
        for packet in [1, 2] {
            store
                .add_message(radio, &text(packet, 7, BROADCAST, true))
                .await
                .unwrap();
        }

        // Back from the broker: got by someone, still out as far as radios
        // go; then no radio passed it on.
        let back = store
            .ack(radio, 1, 7, None, AckWay::Mqtt)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(back.status, MessageStatus::Sending);
        assert!(back.via_mqtt);
        let given_up = store
            .ack(radio, 1, 7, Some("MAX_RETRANSMIT"), AckWay::Air)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(given_up.status, MessageStatus::Failed);
        assert!(given_up.via_mqtt);

        // Back from the broker, then passed on by a radio.
        store.ack(radio, 2, 7, None, AckWay::Network).await.unwrap();
        let passed = store
            .ack(radio, 2, 7, None, AckWay::Air)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(passed.status, MessageStatus::Sent);
        assert!(!passed.via_mqtt);
        assert!(!store.message(passed.id).await.unwrap().unwrap().via_mqtt);
        let kept = store.message(back.id).await.unwrap().unwrap();
        assert!(kept.via_mqtt);
    }

    #[tokio::test]
    async fn a_direct_copy_back_through_mqtt_is_nobody() {
        let store = Store::in_memory().await;
        let radio = store.add_radio(&home()).await.unwrap().id;
        for packet in [1, 2] {
            store
                .add_message(radio, &text(packet, 7, 9, true))
                .await
                .unwrap();
        }

        // Its own copy back from the broker or the network: still out.
        for way in [AckWay::Mqtt, AckWay::Network] {
            let back = store.ack(radio, 1, 7, None, way).await.unwrap().unwrap();
            assert_eq!(back.status, MessageStatus::Sending);
            assert!(!back.via_mqtt);
        }

        // Acknowledged by node 9 through MQTT: delivered so.
        let delivered = store
            .ack(radio, 2, 9, None, AckWay::Mqtt)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(delivered.status, MessageStatus::Delivered);
        assert!(delivered.via_mqtt);
    }

    #[tokio::test]
    async fn messages_gather_by_who_they_were_exchanged_with() {
        let store = Store::in_memory().await;
        let radio = store.add_radio(&home()).await.unwrap().id;
        for row in [
            text(1, 9, BROADCAST, false),
            text(2, 9, 7, false),
            text(3, 7, 9, true),
            text(4, 8, 7, false),
            text(5, 8, BROADCAST, false),
        ] {
            store.add_message(radio, &row).await.unwrap();
        }

        let with_nine = store
            .messages(radio, Peer::Node { node: 9 }, None, 50)
            .await
            .unwrap();
        let ids: Vec<_> = with_nine.iter().map(|m| m.packet_id).collect();
        assert_eq!(ids, [2, 3]);

        let channel = store
            .messages(radio, Peer::Channel { channel: 0 }, None, 1)
            .await
            .unwrap();
        assert_eq!(channel[0].packet_id, 5, "the newest page");
        let before = store
            .messages(radio, Peer::Channel { channel: 0 }, Some(channel[0].id), 50)
            .await
            .unwrap();
        assert_eq!(before[0].packet_id, 1);

        let conversations = store.conversations(radio).await.unwrap();
        let peers: Vec<_> = conversations
            .iter()
            .map(|c| (c.peer, c.last.as_ref().unwrap().packet_id))
            .collect();
        assert_eq!(
            peers,
            [
                (Peer::Channel { channel: 0 }, 5),
                (Peer::Node { node: 8 }, 4),
                (Peer::Node { node: 9 }, 3),
            ]
        );
    }

    #[tokio::test]
    async fn a_conversation_is_read_after_and_around_a_message() {
        let store = Store::in_memory().await;
        let radio = store.add_radio(&home()).await.unwrap().id;
        for packet in 1..=9 {
            store
                .add_message(radio, &text(packet, 9, BROADCAST, false))
                .await
                .unwrap();
        }
        // Another conversation's, in between, is not among them.
        store
            .add_message(radio, &text(10, 9, 7, false))
            .await
            .unwrap();
        let channel = Peer::Channel { channel: 0 };
        let all = store.messages(radio, channel, None, 50).await.unwrap();
        let id = |packet: u32| all.iter().find(|m| m.packet_id == packet).unwrap().id;
        let packets =
            |messages: Vec<Message>| -> Vec<u32> { messages.iter().map(|m| m.packet_id).collect() };

        let after = store
            .messages_in(radio, channel, Span::After(id(6)), 2)
            .await
            .unwrap();
        assert_eq!(packets(after), [7, 8]);

        let around = store
            .messages_in(radio, channel, Span::Around(id(5)), 4)
            .await
            .unwrap();
        assert_eq!(packets(around), [4, 5, 6, 7]);
        let at_the_start = store
            .messages_in(radio, channel, Span::Around(id(1)), 4)
            .await
            .unwrap();
        assert_eq!(packets(at_the_start), [1, 2, 3]);
        let alone = store
            .messages_in(radio, channel, Span::Around(id(9)), 1)
            .await
            .unwrap();
        assert_eq!(packets(alone), [9]);
    }

    #[tokio::test]
    async fn messages_are_found_by_their_words() {
        let store = Store::in_memory().await;
        let radio = store.add_radio(&home()).await.unwrap().id;
        let other = store.add_radio(&home()).await.unwrap().id;
        let says = |packet_id, from, to, outgoing, said: &str| NewMessageRow {
            text: said.to_owned(),
            ..text(packet_id, from, to, outgoing)
        };
        for row in [
            says(1, 9, BROADCAST, false, "Mañana subo al Monte Xalo"),
            says(2, 9, 7, false, "¿Subes al monte?"),
            says(3, 7, 9, true, "Sí, mañana a las 10"),
            says(4, 8, BROADCAST, false, "Que tal o monte"),
            NewMessageRow {
                emoji: true,
                reply_id: Some(1),
                ..says(5, 8, BROADCAST, false, "monte")
            },
        ] {
            store.add_message(radio, &row).await.unwrap();
        }
        store
            .add_message(other, &says(6, 9, BROADCAST, false, "monte"))
            .await
            .unwrap();
        let find_in = |text: &'static str, peers: Vec<Peer>, author, order| {
            let store = &store;
            async move {
                let search = MessageSearch {
                    text,
                    peers: &peers,
                    author,
                    sender: None,
                    order,
                };
                store
                    .search_messages(radio, &search, SearchPage::default(), 50)
                    .await
                    .unwrap()
                    .into_iter()
                    .map(|hit| (hit.peer, hit.message.packet_id))
                    .collect::<Vec<_>>()
            }
        };
        let find = |text: &'static str, peer: Option<Peer>, author| {
            find_in(
                text,
                peer.into_iter().collect(),
                author,
                SearchOrder::Recent,
            )
        };
        let channel = Peer::Channel { channel: 0 };
        let nine = Peer::Node { node: 9 };
        let eight = Peer::Node { node: 8 };

        // In any case, a piece of a word, the newest first; not reactions,
        // nor another radio's.
        assert_eq!(
            find("MONTE", None, None).await,
            [(channel, 4), (nine, 2), (channel, 1)]
        );
        assert_eq!(
            find("ont", None, None).await,
            [(channel, 4), (nine, 2), (channel, 1)]
        );
        // Without minding accents, either way.
        assert_eq!(find("manana", None, None).await, [(nine, 3), (channel, 1)]);
        assert_eq!(find("súbo", None, None).await, [(channel, 1)]);
        // Every word, short ones too.
        assert_eq!(find("mañana  al", None, None).await, [(channel, 1)]);
        assert_eq!(find("10", None, None).await, [(nine, 3)]);
        // In some conversations, by one author.
        assert_eq!(find("monte", Some(nine), None).await, [(nine, 2)]);
        assert_eq!(
            find_in("monte", vec![nine, channel], None, SearchOrder::Recent).await,
            [(channel, 4), (nine, 2), (channel, 1)]
        );
        assert!(
            find_in("monte", vec![eight], None, SearchOrder::Recent)
                .await
                .is_empty()
        );
        assert_eq!(find("monte", None, Some(8)).await, [(channel, 4)]);
        // Quotes are words like any other.
        assert!(find("\"monte", None, None).await.is_empty());
        assert!(find("   ", None, None).await.is_empty());

        // Further back, the newest first; further on, the most relevant.
        let first = find("monte", None, None).await;
        let search = MessageSearch {
            text: "monte",
            peers: &[],
            author: None,
            sender: None,
            order: SearchOrder::Recent,
        };
        let newest = store
            .search_messages(radio, &search, SearchPage::default(), 1)
            .await
            .unwrap();
        assert_eq!(newest.len(), 1);
        let back = SearchPage {
            before: Some(newest[0].message.id),
            offset: 0,
        };
        let older = store
            .search_messages(radio, &search, back, 50)
            .await
            .unwrap();
        assert_eq!(older.len(), first.len() - 1);

        // Forgotten, and no longer found.
        let gone = newest[0].message.id;
        store.forget_message(radio, gone).await.unwrap();
        assert_eq!(find("monte", None, None).await, [(nine, 2), (channel, 1)]);

        // The most relevant first: the word in fewer others, the newest
        // last; with only short words, which are not ranked, the newest
        // first. Further on, past those read.
        store
            .add_message(
                radio,
                &says(
                    7,
                    8,
                    BROADCAST,
                    false,
                    "Esta tarde imos todos xuntos dar unha volta longa polo monte",
                ),
            )
            .await
            .unwrap();
        assert_eq!(
            find("monte", None, None).await,
            [(channel, 7), (nine, 2), (channel, 1)]
        );
        assert_eq!(
            find_in("monte", Vec::new(), None, SearchOrder::Relevance).await,
            [(nine, 2), (channel, 1), (channel, 7)]
        );
        assert_eq!(
            find_in("al", Vec::new(), None, SearchOrder::Relevance).await,
            [(nine, 2), (channel, 1)]
        );
        let relevant = MessageSearch {
            order: SearchOrder::Relevance,
            ..search
        };
        let on = SearchPage {
            before: None,
            offset: 1,
        };
        let rest = store
            .search_messages(radio, &relevant, on, 50)
            .await
            .unwrap();
        let rest: Vec<_> = rest.iter().map(|h| h.message.packet_id).collect();
        assert_eq!(rest, [1, 7]);

        // By the name a sender gave, as on a MeshCore channel, with no node.
        store
            .add_message(
                radio,
                &NewMessageRow {
                    sender_name: Some("EA1XYZ".to_owned()),
                    ..says(8, 0, BROADCAST, false, "Subo ao monte")
                },
            )
            .await
            .unwrap();
        let named = MessageSearch {
            sender: Some("EA1XYZ"),
            ..search
        };
        let found = store
            .search_messages(radio, &named, SearchPage::default(), 50)
            .await
            .unwrap();
        let found: Vec<_> = found.iter().map(|h| h.message.packet_id).collect();
        assert_eq!(found, [8]);
    }

    #[tokio::test]
    async fn what_was_left_behind_is_told_and_forgotten() {
        use crate::channels::fingerprint;
        let store = Store::in_memory().await;
        let radio = store.add_radio(&home()).await.unwrap().id;
        let slot = |index: u32, name: &str| Slot {
            index,
            fingerprint: fingerprint(name, &[1]),
            name: name.into(),
        };
        let on = |packet_id: u32, channel: u32| NewMessageRow {
            channel,
            ..text(packet_id, 9, BROADCAST, false)
        };
        // A and B, then B taken off the radio, with two messages left.
        let both = [slot(0, "A"), slot(1, "B")];
        assert!(store.follow_channels(radio, &both, 10).await.unwrap());
        for row in [on(1, 0), on(2, 1), on(3, 1)] {
            store.add_message(radio, &row).await.unwrap();
        }
        assert!(store.follow_channels(radio, &both[..1], 20).await.unwrap());
        // With 5, kept, and with 6, gone: one each way.
        store.save_node(radio, &node(5, "Faro")).await.unwrap();
        for row in [
            text(4, 5, 1, false),
            text(5, 6, 1, false),
            text(6, 1, 6, true),
        ] {
            store.add_message(radio, &row).await.unwrap();
        }

        let storage = store.storage().await.unwrap();
        assert_eq!(storage.messages, 6);
        assert_eq!(
            (
                storage.gone_channels.conversations,
                storage.gone_channels.messages
            ),
            (1, 2)
        );
        assert_eq!(
            (
                storage.gone_directs.conversations,
                storage.gone_directs.messages
            ),
            (1, 2)
        );
        assert_eq!(store.forget_gone_channels().await.unwrap(), 2);
        assert_eq!(store.forget_gone_directs().await.unwrap(), 2);
        let storage = store.storage().await.unwrap();
        assert_eq!(storage.messages, 2);
        assert_eq!(storage.gone_channels, meshctl_api::Gone::default());
        assert_eq!(storage.gone_directs, meshctl_api::Gone::default());
        // Old messages, by when.
        assert_eq!(store.prune_messages(2).await.unwrap(), 1);
    }

    #[tokio::test]
    async fn a_channel_is_one_conversation_wherever_it_is() {
        use crate::channels::fingerprint;
        let store = Store::in_memory().await;
        let radio = store.add_radio(&home()).await.unwrap().id;
        let slot = |index: u32, name: &str| Slot {
            index,
            fingerprint: fingerprint(name, &[1]),
            name: name.into(),
        };
        let on = |packet_id: u32, channel: u32| NewMessageRow {
            channel,
            ..text(packet_id, 9, BROADCAST, false)
        };
        let in_channel = |channel: u32| {
            let store = store.clone();
            async move {
                store
                    .messages(radio, Peer::Channel { channel }, None, 50)
                    .await
                    .unwrap()
                    .iter()
                    .map(|m| (m.packet_id, m.channel))
                    .collect::<Vec<_>>()
            }
        };
        // Heard before the radio says which channels it has: known by slot.
        store.add_message(radio, &on(1, 1)).await.unwrap();
        let first = [slot(0, "A"), slot(1, "B"), slot(2, "C")];
        assert!(store.follow_channels(radio, &first, 10).await.unwrap());
        for row in [on(2, 0), on(3, 2)] {
            store.add_message(radio, &row).await.unwrap();
        }
        assert_eq!(in_channel(1).await, [(1, 1)]);

        // B and C swap: each conversation goes with its channel, and its
        // messages say the slot it has now.
        let swapped = [slot(0, "A"), slot(1, "C"), slot(2, "B")];
        assert!(store.follow_channels(radio, &swapped, 20).await.unwrap());
        assert_eq!(in_channel(1).await, [(3, 1)]);
        assert_eq!(in_channel(2).await, [(1, 2)]);

        // B renamed where it is: still its conversation.
        let renamed = [slot(0, "A"), slot(1, "C"), slot(2, "Be")];
        store.follow_channels(radio, &renamed, 30).await.unwrap();
        assert_eq!(in_channel(2).await, [(1, 2)]);

        // Gone: in no conversation; and back elsewhere, with its messages.
        let without = [slot(0, "A"), slot(1, "C")];
        store.follow_channels(radio, &without, 40).await.unwrap();
        assert_eq!(store.conversations(radio).await.unwrap().len(), 2);
        let back = [slot(0, "A"), slot(1, "C"), slot(5, "Be")];
        store.follow_channels(radio, &back, 50).await.unwrap();
        assert_eq!(in_channel(5).await, [(1, 5)]);

        // Twice the very same: one conversation, in both slots.
        let twice = [slot(0, "A"), slot(1, "C"), slot(5, "Be"), slot(6, "A")];
        store.follow_channels(radio, &twice, 60).await.unwrap();
        assert_eq!(in_channel(6).await, in_channel(0).await);
        // Forgetting one of them forgets nothing; the other, all of it.
        store.forget_channel(radio, 6).await.unwrap();
        store.follow_channels(radio, &back, 70).await.unwrap();
        assert_eq!(in_channel(0).await, [(2, 0)]);
        store.forget_channel(radio, 5).await.unwrap();
        let left: i64 = sqlx::query_scalar("SELECT count(*) FROM message")
            .fetch_one(&store.pool)
            .await
            .unwrap();
        assert_eq!(left, 2);
    }

    #[tokio::test]
    async fn a_channel_taken_off_is_forgotten_by_itself() {
        use crate::channels::fingerprint;
        let store = Store::in_memory().await;
        let radio = store.add_radio(&home()).await.unwrap().id;
        let slot = |index: u32, name: &str| Slot {
            index,
            fingerprint: fingerprint(name, &[1]),
            name: name.into(),
        };
        let on = |packet_id: u32, channel: u32| NewMessageRow {
            channel,
            ..text(packet_id, 9, BROADCAST, false)
        };
        let count = || async {
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM message")
                .fetch_one(&store.pool)
                .await
                .unwrap()
        };
        let all = [slot(0, "A"), slot(1, "B"), slot(2, "C"), slot(3, "A")];
        store.follow_channels(radio, &all, 10).await.unwrap();
        for row in [on(1, 0), on(2, 1), on(3, 2)] {
            store.add_message(radio, &row).await.unwrap();
        }
        // B, its slot still read as B: forgotten.
        store
            .forget_channel_print(radio, &fingerprint("B", &[1]), 1)
            .await
            .unwrap();
        assert_eq!(count().await, 2);
        // C, its slot already read back empty: forgotten too.
        let without = [slot(0, "A"), slot(3, "A")];
        store.follow_channels(radio, &without, 20).await.unwrap();
        store
            .forget_channel_print(radio, &fingerprint("C", &[1]), 2)
            .await
            .unwrap();
        assert_eq!(count().await, 1);
        // A, in another slot too: kept.
        store
            .forget_channel_print(radio, &fingerprint("A", &[1]), 3)
            .await
            .unwrap();
        assert_eq!(count().await, 1);
    }

    #[tokio::test]
    async fn a_kind_from_the_future_is_left_alone() {
        let store = Store::in_memory().await;
        sqlx::query(
            "INSERT INTO radio (name, kind, address, created_at) VALUES ('x', 'lorawan', 'h', 0)",
        )
        .execute(&store.pool)
        .await
        .unwrap();
        assert!(store.radios().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn the_data_directory_is_made_if_missing() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("nested");
        let store = Store::open(&data).await.unwrap();
        store.add_radio(&home()).await.unwrap();
        store.close().await;
        assert!(data.join(DATABASE_FILE).exists());
    }

    #[tokio::test]
    async fn telemetry_followed_is_kept_and_what_comes_is_an_answer() {
        let store = Store::in_memory().await;
        let radio = store.add_radio(&home()).await.unwrap().id;
        assert!(store.telemetry_watches(radio).await.unwrap().is_empty());
        store
            .set_telemetry_watch(radio, 7, Some((Some(0.1), None)))
            .await
            .unwrap();
        store
            .set_telemetry_watch(radio, 7, Some((Some(0.25), Some(1.5))))
            .await
            .unwrap();
        assert_eq!(
            store.telemetry_watches(radio).await.unwrap(),
            vec![(7, Some(0.25), Some(1.5))]
        );
        let reply = meshctl_api::RequestReply::Telemetry {
            readings: vec![meshctl_api::SensorReading {
                channel: 1,
                kind: "voltage".into(),
                values: vec![4.05],
            }],
        };
        let pushed = store.add_pushed(radio, 7, &reply, 1_000).await.unwrap();
        assert!(pushed.pushed);
        assert_eq!(pushed.kind, meshctl_api::RequestKind::Telemetry);
        assert_eq!(pushed.status, meshctl_api::RequestStatus::Answered);
        assert_eq!((pushed.at, pushed.answered_at), (1_000, Some(1_000)));
        assert_eq!(pushed.reply, Some(reply));
        // Nothing waits for it.
        assert!(
            !store
                .is_asking(radio, 7, meshctl_api::RequestKind::Telemetry)
                .await
                .unwrap()
        );
        store.set_telemetry_watch(radio, 7, None).await.unwrap();
        assert!(store.telemetry_watches(radio).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_room_password_is_kept_not_in_plain_sight() {
        let store = Store::in_memory().await;
        let radio = store.add_radio(&home()).await.unwrap().id;
        assert_eq!(store.node_password(radio, 7).await.unwrap(), None);
        store
            .set_node_password(radio, 7, Some("sésamo"))
            .await
            .unwrap();
        let (kept,): (String,) = sqlx::query_as("SELECT password FROM node_password")
            .fetch_one(&store.pool)
            .await
            .unwrap();
        assert_ne!(kept, "sésamo");
        assert_eq!(
            store.node_password(radio, 7).await.unwrap().as_deref(),
            Some("sésamo")
        );
        store.set_node_password(radio, 7, None).await.unwrap();
        assert_eq!(store.node_password(radio, 7).await.unwrap(), None);
    }
}
