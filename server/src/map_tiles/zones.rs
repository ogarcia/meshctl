// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! Zones of OpenFreeMap's vector maps, downloaded as asked, to be seen with
//! no connection, as OpenFreeMap lets maps be: each download started by
//! whoever wants it, of no more than 3,000 tiles and 50 MB, at most four
//! requests at a time. A zone too large for that at the most detail is
//! downloaded with less, as fits; one too large even at the least is not.
//!
//! Each zone is a directory of its own, with what is known of it in
//! `zone.json` and its tiles as `z/x/y.pbf`, of no version: the same tile
//! is given whatever version of the maps asks for it. What every map needs
//! besides (the styles, the tiles' description, fonts, icons, the shaded
//! relief of the least detail) is downloaded with each zone into `common`,
//! shared, and given when the source cannot be reached.
//!
//! Places are found by their name at Nominatim, as its usage policy asks:
//! one search at a time, a second apart at least, each kept to be given
//! again, asked for as a search is made and not as it is written.

use super::{
    AT_ONCE, Fetched, MOST, MapEvent, MapTiles, Meta, Missing, Piece, Source, data_path, fetch,
    meta_path, now, read_kept, write,
};
use anyhow::{Context, Result, anyhow};
use meshctl_api::{MapArea, MapPlace, MapZone, MapZoneAsk, MapZonePlan, MapZoneState};

/// The most points a zone's shape may have, all of its rings together.
const SHAPE_MOST: usize = 20_000;
use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Where places are searched by name.
pub const NOMINATIM_URL: &str = "https://nominatim.openstreetmap.org";
/// Its styles, every one the panel shows.
const STYLES: [&str; 5] = ["liberty", "fiord", "positron", "dark", "bright"];
/// Their icons.
const SPRITES: [&str; 4] = ["ofm.json", "ofm.png", "ofm@2x.json", "ofm@2x.png"];
const SPRITES_DIR: &str = "ofm_f384";
/// Their fonts, and the characters of them downloaded: Latin, Greek and
/// Cyrillic, and punctuation.
const FONTS: [&str; 3] = ["Noto Sans Regular", "Noto Sans Bold", "Noto Sans Italic"];
const RANGES: [&str; 6] = [
    "0-255",
    "256-511",
    "512-767",
    "768-1023",
    "1024-1279",
    "8192-8447",
];
/// The shaded relief the maps have at the least detail, up to this zoom.
const RELIEF_ZOOM: u8 = 6;
/// How often, at most, a download's progress is told.
const TOLD_EVERY: i64 = 1_000;
/// Between two searches, as Nominatim asks.
const SEARCH_APART: Duration = Duration::from_secs(1);
/// Searches kept, the oldest let go past these.
const SEARCHES_KEPT: usize = 200;
/// An outline larger than this is not given: the place's area is.
const OUTLINE_MOST: usize = 300_000;

/// Why a zone could not be downloaded, or found.
#[derive(Debug)]
pub enum ZoneError {
    /// Not a part of the world, or one across the antimeridian.
    BadArea,
    /// Too large even at the least detail downloaded.
    TooLarge,
    /// Another is being downloaded: one at a time.
    Busy,
    NotFound,
    Failed(anyhow::Error),
}

impl From<anyhow::Error> for ZoneError {
    fn from(err: anyhow::Error) -> Self {
        Self::Failed(err)
    }
}

pub(super) struct Zones {
    dir: PathBuf,
    nominatim: String,
    /// What is known of each, read once.
    list: Mutex<Option<Vec<MapZone>>>,
    /// The one being downloaded, and what stops it.
    running: Mutex<Option<(u32, Arc<AtomicBool>)>>,
    searched: tokio::sync::Mutex<Searched>,
}

#[derive(Default)]
struct Searched {
    last: Option<Instant>,
    kept: HashMap<(String, String), Vec<MapPlace>>,
    order: VecDeque<(String, String)>,
}

impl Zones {
    pub(super) fn new(dir: PathBuf, nominatim: String) -> Self {
        Self {
            dir,
            nominatim: nominatim.trim_end_matches('/').to_owned(),
            list: Mutex::new(None),
            running: Mutex::new(None),
            searched: tokio::sync::Mutex::default(),
        }
    }

    fn zone_dir(&self, id: u32) -> PathBuf {
        self.dir.join("zones").join(id.to_string())
    }

    fn common_dir(&self) -> PathBuf {
        self.dir.join("common")
    }

    /// Every zone, read from disk the first time: one left being
    /// downloaded as meshctl stopped, incomplete.
    fn read(&self) -> Vec<MapZone> {
        let mut list = self.list.lock().expect("zones");
        if let Some(list) = list.as_ref() {
            return list.clone();
        }
        let mut read: Vec<MapZone> = std::fs::read_dir(self.dir.join("zones"))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let text = std::fs::read(entry.path().join("zone.json")).ok()?;
                serde_json::from_slice::<MapZone>(&text)
                    .inspect_err(|err| tracing::warn!(%err, "a map zone not readable"))
                    .ok()
            })
            .map(|mut zone| {
                if zone.state == MapZoneState::Downloading {
                    zone.state = MapZoneState::Incomplete;
                }
                zone
            })
            .collect();
        read.sort_by_key(|zone| zone.id);
        *list = Some(read.clone());
        read
    }

    /// Keeps what is known of a zone, on disk and here.
    fn keep(&self, zone: &MapZone) -> Result<()> {
        write(
            &self.zone_dir(zone.id).join("zone.json"),
            &serde_json::to_vec_pretty(zone)?,
        )?;
        let mut list = self.list.lock().expect("zones");
        let list = list.get_or_insert_with(Vec::new);
        match list.iter_mut().find(|z| z.id == zone.id) {
            Some(kept) => *kept = zone.clone(),
            None => list.push(zone.clone()),
        }
        Ok(())
    }

    /// A vector tile, if a zone has it.
    fn tile(&self, z: u32, x: u32, y: u32) -> Option<Piece> {
        self.read()
            .iter()
            .filter(|zone| z <= u32::from(zone.max_zoom))
            .filter(|zone| {
                let (x0, x1, y0, y1) = tiles_of(&zone.area, z);
                (x0..=x1).contains(&x) && (y0..=y1).contains(&y)
            })
            .find_map(|zone| {
                let body = std::fs::read(tile_path(&self.zone_dir(zone.id), z, x, y)).ok()?;
                Some(Piece {
                    body,
                    content_type: "application/x-protobuf".to_owned(),
                })
            })
    }

    /// Whether a zone has a vector tile's place with less detail: its
    /// tile there at the most detailed zoom it took in full.
    fn shallow(&self, z: u32, x: u32, y: u32) -> bool {
        self.read().iter().any(|zone| {
            let Some(reached) = zone.reached_zoom.map(u32::from) else {
                return false;
            };
            z > reached
                && tile_path(
                    &self.zone_dir(zone.id),
                    reached,
                    x >> (z - reached),
                    y >> (z - reached),
                )
                .exists()
        })
    }

    /// What every map needs, if it was downloaded with the zones.
    fn common(&self, relative: &Path) -> Option<Piece> {
        let dir = self.common_dir();
        read_kept(
            &dir.join(data_path(relative)),
            &dir.join(meta_path(relative)),
        )
        .map(|(piece, _)| piece)
    }
}

/// Where a zone keeps a tile.
fn tile_path(dir: &Path, z: u32, x: u32, y: u32) -> PathBuf {
    dir.join(z.to_string())
        .join(x.to_string())
        .join(format!("{y}.pbf"))
}

/// The columns and rows of tiles at a zoom that an area takes: west to
/// east, north to south.
fn tiles_of(area: &MapArea, z: u32) -> (u32, u32, u32, u32) {
    let n = f64::from(1u32 << z);
    let most = (1u32 << z) - 1;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let column = |lon: f64| (((lon + 180.0) / 360.0 * n).floor().max(0.0) as u32).min(most);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let row = |lat: f64| {
        let lat = lat.clamp(-85.051_128, 85.051_128).to_radians();
        let y = (1.0 - (lat.tan() + 1.0 / lat.cos()).ln() / std::f64::consts::PI) / 2.0 * n;
        (y.floor().max(0.0) as u32).min(most)
    };
    (
        column(area.west),
        column(area.east),
        row(area.north),
        row(area.south),
    )
}

/// What a zone takes of the world: its area, and the rings of its shape,
/// as `[lon, lat]`; a zone with no shape, all of its area, as one ring.
#[derive(Debug, Clone, PartialEq)]
pub struct Extent {
    area: MapArea,
    rings: Vec<Vec<[f64; 2]>>,
}

impl Extent {
    /// All of an area.
    fn of_area(area: MapArea) -> Self {
        let (w, s, e, n) = (area.west, area.south, area.east, area.north);
        Self {
            area,
            rings: vec![vec![[w, n], [e, n], [e, s], [w, s]]],
        }
    }

    /// An area, or the shape in it if there is one, whose area is then
    /// its own: none if not a part of the world, or a shape of rings of
    /// less than three points, or of too many.
    pub fn new(area: MapArea, shape: Option<&[Vec<[f64; 2]>]>) -> Result<Self, ZoneError> {
        let Some(rings) = shape else {
            if !fine(&area) {
                return Err(ZoneError::BadArea);
            }
            return Ok(Self::of_area(area));
        };
        let points: usize = rings.iter().map(Vec::len).sum();
        if rings.is_empty() || rings.iter().any(|r| r.len() < 3) || points > SHAPE_MOST {
            return Err(ZoneError::BadArea);
        }
        let mut area = MapArea {
            west: f64::INFINITY,
            south: f64::INFINITY,
            east: f64::NEG_INFINITY,
            north: f64::NEG_INFINITY,
        };
        for &[lon, lat] in rings.iter().flatten() {
            area.west = area.west.min(lon);
            area.east = area.east.max(lon);
            area.south = area.south.min(lat);
            area.north = area.north.max(lat);
        }
        if !fine(&area) {
            return Err(ZoneError::BadArea);
        }
        Ok(Self {
            area,
            rings: rings.to_vec(),
        })
    }

    /// A zone's, as it was asked for.
    fn of_zone(zone: &MapZone) -> Self {
        Self::new(zone.area, zone.shape.as_deref()).unwrap_or_else(|_| Self::of_area(zone.area))
    }

    /// Its area.
    pub fn area(&self) -> MapArea {
        self.area
    }
}

/// The latitude of a row's northern edge, at a zoom of `n` rows.
fn row_north(y: u32, n: f64) -> f64 {
    (std::f64::consts::PI * (1.0 - 2.0 * f64::from(y) / n))
        .sinh()
        .atan()
        .to_degrees()
}

/// The tiles a zone takes at a zoom, as (column, row): row by row, the
/// columns each ring of its shape takes between the row's edges.
fn tiles_in(extent: &Extent, z: u32) -> Vec<(u32, u32)> {
    let n = f64::from(1u32 << z);
    let most = (1u32 << z) - 1;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let column = |lon: f64| (((lon + 180.0) / 360.0 * n).floor().max(0.0) as u32).min(most);
    let (_, _, y0, y1) = tiles_of(&extent.area, z);
    let mut tiles = Vec::new();
    for y in y0..=y1 {
        let (north, south) = (row_north(y, n), row_north(y + 1, n));
        let mut spans: Vec<(u32, u32)> = Vec::new();
        for ring in &extent.rings {
            let (mut west, mut east) = (f64::INFINITY, f64::NEG_INFINITY);
            for (i, &[lon1, lat1]) in ring.iter().enumerate() {
                let [lon2, lat2] = ring[(i + 1) % ring.len()];
                let (low, high) = (lat1.min(lat2), lat1.max(lat2));
                if high < south || low > north {
                    continue;
                }
                if (lat2 - lat1).abs() < f64::EPSILON {
                    west = west.min(lon1.min(lon2));
                    east = east.max(lon1.max(lon2));
                    continue;
                }
                // The edge's part between the row's edges.
                for lat in [low.max(south), high.min(north)] {
                    let lon = lon1 + (lon2 - lon1) * (lat - lat1) / (lat2 - lat1);
                    west = west.min(lon);
                    east = east.max(lon);
                }
            }
            if west <= east {
                spans.push((column(west), column(east)));
            }
        }
        // Rings side by side, or one in another, take a column once.
        spans.sort_unstable();
        let mut merged: Vec<(u32, u32)> = Vec::new();
        for (from, to) in spans {
            match merged.last_mut() {
                Some(last) if from <= last.1 + 1 => last.1 = last.1.max(to),
                _ => merged.push((from, to)),
            }
        }
        for (from, to) in merged {
            tiles.extend((from..=to).map(|x| (x, y)));
        }
    }
    tiles
}

/// How many tiles a zone takes at a zoom.
fn count_at(extent: &Extent, z: u32) -> u32 {
    u32::try_from(tiles_in(extent, z).len()).unwrap_or(u32::MAX)
}

/// The tiles a zone takes, to its most detailed zoom, with its shaded
/// relief.
fn count(extent: &Extent, max_zoom: u8) -> u32 {
    let planet: u32 = (0..=u32::from(max_zoom))
        .map(|z| count_at(extent, z))
        .fold(0, u32::saturating_add);
    let relief: u32 = (0..=u32::from(RELIEF_ZOOM.min(max_zoom)))
        .map(|z| count_at(extent, z))
        .fold(0, u32::saturating_add);
    planet.saturating_add(relief)
}

/// Whether it is a part of the world: west of east and south of north,
/// not across the antimeridian.
fn fine(area: &MapArea) -> bool {
    let all = [area.west, area.south, area.east, area.north];
    all.iter().all(|v| v.is_finite())
        && (-180.0..=180.0).contains(&area.west)
        && (-180.0..=180.0).contains(&area.east)
        && (-90.0..=90.0).contains(&area.south)
        && (-90.0..=90.0).contains(&area.north)
        && area.west < area.east
        && area.south < area.north
}

/// What downloading a zone would be: as detailed as fits.
pub fn plan(extent: &Extent) -> MapZonePlan {
    let fitting = (MapZonePlan::LEAST_ZOOM..=MapZonePlan::MOST_ZOOM)
        .rev()
        .map(|zoom| (zoom, count(extent, zoom)))
        .find(|(_, tiles)| *tiles <= MapZonePlan::MOST_TILES);
    match fitting {
        Some((max_zoom, tiles)) => MapZonePlan {
            max_zoom,
            tiles,
            lowered: max_zoom < MapZonePlan::MOST_ZOOM,
            fits: true,
        },
        None => MapZonePlan {
            max_zoom: MapZonePlan::LEAST_ZOOM,
            tiles: count(extent, MapZonePlan::LEAST_ZOOM),
            lowered: true,
            fits: false,
        },
    }
}

/// The most detailed zoom downloaded in full, of `done` tiles taken in
/// order, the shaded relief's `relief` first and then each zoom's; none
/// if not even the least detail was.
fn reached(extent: &Extent, max_zoom: u8, done: usize, relief: usize) -> Option<u8> {
    let mut taken = relief;
    let mut reached = None;
    for z in 0..=max_zoom {
        taken += count_at(extent, u32::from(z)) as usize;
        if taken > done {
            break;
        }
        reached = Some(z);
    }
    reached
}

/// What every map needs besides its tiles, by where OpenFreeMap has it.
fn common_paths() -> Vec<String> {
    let mut paths: Vec<String> = STYLES.iter().map(|s| format!("styles/{s}")).collect();
    paths.push("planet".to_owned());
    paths.extend(SPRITES.iter().map(|s| format!("sprites/{SPRITES_DIR}/{s}")));
    for font in FONTS {
        paths.extend(RANGES.iter().map(|r| format!("fonts/{font}/{r}.pbf")));
    }
    paths
}

/// What a download is to fetch, one by one.
#[derive(Debug, Clone, Copy)]
enum Job {
    /// A vector tile, kept in the zone.
    Planet(u32, u32, u32),
    /// A tile of the shaded relief, kept with what is common.
    Relief(u32, u32, u32),
}

impl MapTiles {
    /// Every zone downloaded, or being.
    pub async fn zones(&self) -> Vec<MapZone> {
        let tiles = self.clone();
        tokio::task::spawn_blocking(move || tiles.inner.zones.read())
            .await
            .unwrap_or_default()
    }

    pub(super) async fn zone_tile(&self, z: u32, x: u32, y: u32) -> Option<Piece> {
        let tiles = self.clone();
        tokio::task::spawn_blocking(move || tiles.inner.zones.tile(z, x, y))
            .await
            .ok()
            .flatten()
    }

    /// Whether a zone has a vector tile's place with less detail.
    pub(super) async fn zone_shallow(&self, z: u32, x: u32, y: u32) -> bool {
        let tiles = self.clone();
        tokio::task::spawn_blocking(move || tiles.inner.zones.shallow(z, x, y))
            .await
            .unwrap_or(false)
    }

    pub(super) async fn zone_common(&self, relative: &Path) -> Option<Piece> {
        let (tiles, relative) = (self.clone(), relative.to_owned());
        tokio::task::spawn_blocking(move || tiles.inner.zones.common(&relative))
            .await
            .ok()
            .flatten()
    }

    /// Begins downloading a new zone, as detailed as fits.
    pub async fn add_zone(&self, ask: MapZoneAsk) -> Result<MapZone, ZoneError> {
        let extent = Extent::new(ask.area, ask.shape.as_deref())?;
        let plan = plan(&extent);
        if !plan.fits {
            return Err(ZoneError::TooLarge);
        }
        let id = self.zones().await.iter().map(|z| z.id).max().unwrap_or(0) + 1;
        let now = now();
        let name = ask.name.trim();
        let zone = MapZone {
            id,
            name: if name.is_empty() {
                format!("{id}")
            } else {
                name.chars().take(100).collect()
            },
            area: extent.area(),
            shape: ask.shape,
            max_zoom: plan.max_zoom,
            reached_zoom: None,
            state: MapZoneState::Downloading,
            done: 0,
            tiles: plan.tiles,
            bytes: 0,
            created_at: now,
            updated_at: now,
        };
        self.begin(zone, false)
    }

    /// Downloads a zone again: in full if it was, what it lacks if not.
    pub async fn update_zone(&self, id: u32) -> Result<MapZone, ZoneError> {
        let zone = self
            .zones()
            .await
            .into_iter()
            .find(|z| z.id == id)
            .ok_or(ZoneError::NotFound)?;
        let again = zone.state == MapZoneState::Ready;
        let zone = MapZone {
            state: MapZoneState::Downloading,
            done: 0,
            ..zone
        };
        self.begin(zone, again)
    }

    /// Removes a zone, stopping its download if it is being.
    pub async fn remove_zone(&self, id: u32) -> Result<(), ZoneError> {
        if !self.zones().await.iter().any(|z| z.id == id) {
            return Err(ZoneError::NotFound);
        }
        {
            let running = self.inner.zones.running.lock().expect("running");
            if let Some((running, stop)) = running.as_ref()
                && *running == id
            {
                stop.store(true, Ordering::Relaxed);
            }
        }
        if let Some(list) = self.inner.zones.list.lock().expect("zones").as_mut() {
            list.retain(|z| z.id != id);
        }
        let tiles = self.clone();
        tokio::task::spawn_blocking(move || -> Result<()> {
            let zones = &tiles.inner.zones;
            let dir = zones.zone_dir(id);
            std::fs::remove_dir_all(&dir)
                .or_else(|err| match err.kind() {
                    std::io::ErrorKind::NotFound => Ok(()),
                    _ => Err(err),
                })
                .with_context(|| format!("cannot remove {}", dir.display()))?;
            // No zone left: neither what they needed.
            if zones.read().is_empty() {
                let _ = std::fs::remove_dir_all(zones.common_dir());
            }
            Ok(())
        })
        .await
        .map_err(|err| anyhow!(err))??;
        self.tell(MapEvent::ZoneGone(id));
        Ok(())
    }

    /// Keeps it as begun and downloads it aside: everything again, or only
    /// what it lacks.
    fn begin(&self, zone: MapZone, again: bool) -> Result<MapZone, ZoneError> {
        let stop = Arc::new(AtomicBool::new(false));
        {
            let mut running = self.inner.zones.running.lock().expect("running");
            if running.is_some() {
                return Err(ZoneError::Busy);
            }
            *running = Some((zone.id, stop.clone()));
        }
        if let Err(err) = self.inner.zones.keep(&zone) {
            *self.inner.zones.running.lock().expect("running") = None;
            return Err(err.into());
        }
        self.tell(MapEvent::Zone(zone.clone()));
        let tiles = self.clone();
        let begun = zone.clone();
        tokio::spawn(async move {
            let id = begun.id;
            let ended = tiles.download(begun, again, stop.clone()).await;
            *tiles.inner.zones.running.lock().expect("running") = None;
            // Removed as it was being downloaded: nothing more of it, not
            // even what was written as it was.
            if stop.load(Ordering::Relaxed) {
                let dir = tiles.inner.zones.zone_dir(id);
                let _ = tokio::task::spawn_blocking(move || std::fs::remove_dir_all(dir)).await;
                return;
            }
            match tiles.inner.zones.keep(&ended) {
                Ok(()) => tiles.tell(MapEvent::Zone(ended)),
                Err(err) => {
                    tracing::warn!(
                        zone = id,
                        error = format_args!("{err:#}"),
                        "a map zone not kept"
                    );
                }
            }
        });
        Ok(zone)
    }

    /// Downloads what a zone takes, telling how it goes now and then; what
    /// it ended as.
    async fn download(&self, mut zone: MapZone, again: bool, stop: Arc<AtomicBool>) -> MapZone {
        let version = match self.download_common().await {
            Ok(version) => version,
            Err(err) => {
                tracing::warn!(error = format_args!("{err:#}"), "a map zone not downloaded");
                zone.state = MapZoneState::Failed;
                zone.updated_at = now();
                return zone;
            }
        };
        let dir = self.inner.zones.zone_dir(zone.id);
        // The least detail first, the shaded relief before it: a download
        // stopped short still shows the zone, less detailed.
        let extent = Extent::of_zone(&zone);
        let mut jobs: VecDeque<Job> = VecDeque::new();
        for z in 0..=u32::from(RELIEF_ZOOM.min(zone.max_zoom)) {
            jobs.extend(
                tiles_in(&extent, z)
                    .into_iter()
                    .map(|(x, y)| Job::Relief(z, x, y)),
            );
        }
        let relief = jobs.len();
        for z in 0..=u32::from(zone.max_zoom) {
            jobs.extend(
                tiles_in(&extent, z)
                    .into_iter()
                    .map(|(x, y)| Job::Planet(z, x, y)),
            );
        }
        zone.tiles = u32::try_from(jobs.len()).unwrap_or(u32::MAX);
        let run = Arc::new(Run {
            jobs: Mutex::new(jobs),
            done: AtomicU32::new(0),
            bytes: AtomicU64::new(0),
            fetched: AtomicU64::new(0),
            told: AtomicI64::new(0),
            failed: AtomicBool::new(false),
            full: AtomicBool::new(false),
        });
        let mut workers = tokio::task::JoinSet::new();
        for _ in 0..AT_ONCE {
            let (tiles, run, stop, dir, version) = (
                self.clone(),
                run.clone(),
                stop.clone(),
                dir.clone(),
                version.clone(),
            );
            let zone = zone.clone();
            workers.spawn(async move {
                tiles.work(&zone, &run, &stop, &dir, &version, again).await;
            });
        }
        while workers.join_next().await.is_some() {}
        zone.done = run.done.load(Ordering::Relaxed);
        zone.bytes = run.bytes.load(Ordering::Relaxed);
        zone.updated_at = now();
        zone.state = if run.failed.load(Ordering::Relaxed) {
            MapZoneState::Failed
        } else if run.full.load(Ordering::Relaxed) || zone.done < zone.tiles {
            MapZoneState::Incomplete
        } else {
            MapZoneState::Ready
        };
        zone.reached_zoom = reached(&extent, zone.max_zoom, zone.done as usize, relief);
        zone
    }

    /// One of the four at work on a download, taking what is left until
    /// nothing is, it is stopped, it fails or it is full.
    async fn work(
        &self,
        zone: &MapZone,
        run: &Run,
        stop: &AtomicBool,
        dir: &Path,
        version: &str,
        again: bool,
    ) {
        loop {
            if stop.load(Ordering::Relaxed)
                || run.failed.load(Ordering::Relaxed)
                || run.full.load(Ordering::Relaxed)
            {
                return;
            }
            let Some(job) = run.jobs.lock().expect("jobs").pop_front() else {
                return;
            };
            let (url, path) = match job {
                Job::Planet(z, x, y) => (
                    format!(
                        "{}/planet/{version}/{z}/{x}/{y}.pbf",
                        self.inner.openfreemap_url
                    ),
                    tile_path(dir, z, x, y),
                ),
                Job::Relief(z, x, y) => {
                    let relative = PathBuf::from(Source::OpenFreeMap.folder())
                        .join("natural_earth/ne2sr")
                        .join(z.to_string())
                        .join(x.to_string())
                        .join(format!("{y}.png"));
                    (
                        format!(
                            "{}/natural_earth/ne2sr/{z}/{x}/{y}.png",
                            self.inner.openfreemap_url
                        ),
                        self.inner.zones.common_dir().join(data_path(&relative)),
                    )
                }
            };
            let kept = if again {
                None
            } else {
                std::fs::metadata(&path).ok().map(|m| m.len())
            };
            let size = match kept {
                Some(size) => size,
                None => match self
                    .fetch_into(&url, &path, matches!(job, Job::Relief(..)))
                    .await
                {
                    Ok(size) => {
                        let fetched = run.fetched.fetch_add(size, Ordering::Relaxed) + size;
                        if fetched > MapZonePlan::MOST_BYTES {
                            run.full.store(true, Ordering::Relaxed);
                        }
                        size
                    }
                    Err(err) => {
                        tracing::warn!(error = format_args!("{err:#}"), "a map zone stopped");
                        run.failed.store(true, Ordering::Relaxed);
                        return;
                    }
                },
            };
            let bytes = run.bytes.fetch_add(size, Ordering::Relaxed) + size;
            let done = run.done.fetch_add(1, Ordering::Relaxed) + 1;
            let now = millis();
            let told = run.told.load(Ordering::Relaxed);
            if now - told >= TOLD_EVERY
                && run
                    .told
                    .compare_exchange(told, now, Ordering::Relaxed, Ordering::Relaxed)
                    .is_ok()
            {
                self.tell(MapEvent::Zone(MapZone {
                    done,
                    bytes,
                    ..zone.clone()
                }));
            }
        }
    }

    /// Fetches one into where it is kept, with its type beside it for what
    /// is common; the room it takes. A tile its source has not is none.
    async fn fetch_into(&self, url: &str, path: &Path, with_meta: bool) -> Result<u64> {
        let _permit = self.inner.at_once.acquire().await?;
        let agent = self.inner.agent.clone();
        let (url, path) = (url.to_owned(), path.to_owned());
        tokio::task::spawn_blocking(move || -> Result<u64> {
            let piece = match fetch(&agent, &url, None)? {
                Fetched::Fresh(piece, _) => piece,
                Fetched::NotFound | Fetched::Unchanged(_) => Piece {
                    body: Vec::new(),
                    content_type: "application/octet-stream".to_owned(),
                },
            };
            write(&path, &piece.body)?;
            if with_meta {
                write_meta(&path, &piece.content_type)?;
            }
            Ok(piece.body.len() as u64)
        })
        .await?
    }

    /// Downloads what every map needs besides its tiles; the version of
    /// the tiles their description gives.
    async fn download_common(&self) -> Result<String> {
        let dir = self.inner.zones.common_dir();
        let mut version = None;
        for path in common_paths() {
            let url = format!(
                "{}/{}",
                self.inner.openfreemap_url,
                path.replace(' ', "%20")
            );
            let relative = PathBuf::from(Source::OpenFreeMap.folder()).join(&path);
            let data = dir.join(data_path(&relative));
            let _permit = self.inner.at_once.acquire().await?;
            let agent = self.inner.agent.clone();
            let fetched = tokio::task::spawn_blocking(move || fetch(&agent, &url, None)).await??;
            let Fetched::Fresh(piece, _) = fetched else {
                continue;
            };
            if path == "planet" {
                version = Some(planet_version(&piece.body)?);
            }
            let (body, content_type) = (piece.body, piece.content_type);
            tokio::task::spawn_blocking(move || -> Result<()> {
                write(&data, &body)?;
                write_meta(&data, &content_type)
            })
            .await??;
        }
        version.ok_or_else(|| anyhow!("the maps' tiles are not described"))
    }

    /// Places by their name, as Nominatim finds them, in a language: one
    /// search at a time, a second apart, each kept.
    pub async fn search(&self, query: &str, language: &str) -> Result<Vec<MapPlace>, Missing> {
        let query = query.trim().to_owned();
        if query.is_empty() || query.chars().count() > 200 {
            return Err(Missing::BadPath);
        }
        let language: String = language
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
            .take(20)
            .collect();
        let key = (query.to_lowercase(), language.clone());
        let mut searched = self.inner.zones.searched.lock().await;
        if let Some(found) = searched.kept.get(&key) {
            return Ok(found.clone());
        }
        if let Some(last) = searched.last {
            let since = last.elapsed();
            if since < SEARCH_APART {
                tokio::time::sleep(SEARCH_APART - since).await;
            }
        }
        searched.last = Some(Instant::now());
        let agent = self.inner.agent.clone();
        let url = format!("{}/search", self.inner.zones.nominatim);
        let found = tokio::task::spawn_blocking(move || nominatim(&agent, &url, &query, &language))
            .await
            .map_err(|_| Missing::Unreachable)?
            .map_err(|err| {
                tracing::debug!(error = format_args!("{err:#}"), "a place not searched");
                Missing::Unreachable
            })?;
        searched.kept.insert(key.clone(), found.clone());
        searched.order.push_back(key);
        if searched.order.len() > SEARCHES_KEPT
            && let Some(oldest) = searched.order.pop_front()
        {
            searched.kept.remove(&oldest);
        }
        Ok(found)
    }
}

/// How a download goes, shared by its four at work.
struct Run {
    jobs: Mutex<VecDeque<Job>>,
    done: AtomicU32,
    /// The room the zone takes, what was kept before too.
    bytes: AtomicU64,
    /// What this download fetched: what OpenFreeMap's limit counts, one
    /// download at a time, as started by the person; a zone larger is
    /// gone on with by resuming it, another download.
    fetched: AtomicU64,
    /// When its progress was last told, in milliseconds.
    told: AtomicI64,
    failed: AtomicBool,
    full: AtomicBool,
}

fn millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// Keeps beside what is at `data` its type, as the cache keeps it, for it
/// to be given as it came: fresh for ever, as it is given only when the
/// source cannot be reached.
fn write_meta(data: &Path, content_type: &str) -> Result<()> {
    let name = data
        .to_str()
        .and_then(|d| d.strip_suffix(".data"))
        .map_or_else(|| data.to_owned(), PathBuf::from);
    let meta = Meta {
        content_type: content_type.to_owned(),
        fresh_until: i64::MAX,
        stale_until: None,
        etag: None,
        last_modified: None,
    };
    write(&meta_path(&name), &serde_json::to_vec(&meta)?)
}

/// The version of the tiles their description points to:
/// `.../planet/<version>/{z}/{x}/{y}.pbf`.
fn planet_version(description: &[u8]) -> Result<String> {
    let json: serde_json::Value =
        serde_json::from_slice(description).context("the tiles' description is not readable")?;
    let template = json["tiles"][0]
        .as_str()
        .ok_or_else(|| anyhow!("the tiles' description gives no tiles"))?;
    let (_, after) = template
        .split_once("/planet/")
        .ok_or_else(|| anyhow!("the tiles are not where they were"))?;
    let version = after.split('/').next().unwrap_or_default();
    if version.is_empty()
        || !version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(anyhow!("the tiles' version is not one"));
    }
    Ok(version.to_owned())
}

/// Asks Nominatim for places by their name.
fn nominatim(agent: &ureq::Agent, url: &str, query: &str, language: &str) -> Result<Vec<MapPlace>> {
    let mut request = agent
        .get(url)
        .query("q", query)
        .query("format", "jsonv2")
        .query("limit", "6")
        .query("polygon_geojson", "1")
        .query("polygon_threshold", "0.005");
    if !language.is_empty() {
        request = request.query("accept-language", language);
    }
    let mut answer = request
        .call()
        .with_context(|| format!("cannot search {url}"))?;
    if answer.status().as_u16() != 200 {
        return Err(anyhow!("{url} answered {}", answer.status()));
    }
    let mut body = Vec::new();
    answer
        .body_mut()
        .as_reader()
        .take(MOST + 1)
        .read_to_end(&mut body)?;
    places(&body)
}

/// The places Nominatim gave, each with what it takes of the world.
fn places(body: &[u8]) -> Result<Vec<MapPlace>> {
    let found: Vec<serde_json::Value> =
        serde_json::from_slice(body).context("what was found is not readable")?;
    Ok(found
        .into_iter()
        .filter_map(|place| {
            let edge =
                |at: usize| -> Option<f64> { place["boundingbox"][at].as_str()?.parse().ok() };
            let area = MapArea {
                south: edge(0)?,
                north: edge(1)?,
                west: edge(2)?,
                east: edge(3)?,
            };
            let outline = place
                .get("geojson")
                .filter(|g| matches!(g["type"].as_str(), Some("Polygon" | "MultiPolygon")))
                .filter(|g| g.to_string().len() <= OUTLINE_MOST)
                .cloned();
            Some(MapPlace {
                name: place["display_name"].as_str()?.to_owned(),
                kind: place["addresstype"]
                    .as_str()
                    .or_else(|| place["type"].as_str())
                    .map(str::to_owned),
                area,
                outline,
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn galicia() -> MapArea {
        MapArea {
            west: -9.3,
            south: 41.8,
            east: -6.7,
            north: 43.8,
        }
    }

    #[test]
    fn a_tile_is_where_its_area_is() {
        // A Coruña, at zoom 14.
        let area = MapArea {
            west: -8.41,
            south: 43.36,
            east: -8.41,
            north: 43.36,
        };
        assert_eq!(tiles_of(&area, 14), (7809, 7809, 5997, 5997));
        assert_eq!(tiles_of(&area, 0), (0, 0, 0, 0));
    }

    #[test]
    fn a_zone_too_large_for_the_most_detail_gets_less() {
        let plan = plan(&Extent::of_area(galicia()));
        assert!(plan.fits);
        assert!(plan.lowered);
        assert!(plan.max_zoom < MapZonePlan::MOST_ZOOM);
        assert!(plan.tiles <= MapZonePlan::MOST_TILES);
        // One more zoom would not fit.
        assert!(count(&Extent::of_area(galicia()), plan.max_zoom + 1) > MapZonePlan::MOST_TILES);
        // A town, at the most.
        let town = MapArea {
            west: -8.45,
            south: 43.33,
            east: -8.38,
            north: 43.38,
        };
        let plan = super::plan(&Extent::of_area(town));
        assert_eq!(plan.max_zoom, MapZonePlan::MOST_ZOOM);
        assert!(!plan.lowered);
    }

    #[test]
    fn a_zone_with_a_shape_takes_its_tiles_only() {
        let area = galicia();
        let all = Extent::of_area(area);
        // A triangle in it: half, more or less, of its tiles.
        let ring = vec![
            [area.west, area.north],
            [area.east, area.north],
            [area.west, area.south],
        ];
        let triangle = Extent::new(area, Some(std::slice::from_ref(&ring))).unwrap();
        assert_eq!(triangle.area(), area);
        let (some, every) = (count_at(&triangle, 12), count_at(&all, 12));
        assert!(
            some < every * 3 / 5 && some > every * 2 / 5,
            "{some} of {every}"
        );
        // Every tile it takes is in the area's.
        let whole: std::collections::HashSet<_> = tiles_in(&all, 12).into_iter().collect();
        assert!(tiles_in(&triangle, 12).iter().all(|t| whole.contains(t)));
        // Its corners' tiles are taken, at every zoom.
        for z in [0, 6, 10, 14] {
            let taken: std::collections::HashSet<_> = tiles_in(&triangle, z).into_iter().collect();
            for [lon, lat] in &ring {
                let (x, _, y, _) = tiles_of(
                    &MapArea {
                        west: *lon,
                        south: *lat,
                        east: *lon,
                        north: *lat,
                    },
                    z,
                );
                assert!(taken.contains(&(x, y)), "zoom {z}");
            }
        }
        // More detail fits in it than in the whole area.
        assert!(plan(&triangle).tiles <= MapZonePlan::MOST_TILES);
        assert!(count(&triangle, plan(&all).max_zoom) < count(&all, plan(&all).max_zoom));
        // Two rings far apart: what lies between them is not taken.
        let island = |lon: f64| vec![[lon, 43.0], [lon + 0.01, 43.0], [lon, 43.01]];
        let two = Extent::new(area, Some(&[island(-8.5), island(-7.5)])).unwrap();
        assert!(count_at(&two, 14) < 10);
        // Not a shape: rings of less than three points, none, or across
        // the antimeridian.
        assert!(Extent::new(area, Some(&[ring[..2].to_vec()])).is_err());
        assert!(Extent::new(area, Some(&[])).is_err());
        let across = vec![[179.0, 0.0], [181.0, 0.0], [179.0, 1.0]];
        assert!(Extent::new(area, Some(&[across])).is_err());
    }

    #[test]
    fn a_zone_too_large_for_the_least_detail_does_not_fit() {
        let europe = MapArea {
            west: -25.0,
            south: 34.0,
            east: 45.0,
            north: 71.0,
        };
        assert!(!plan(&Extent::of_area(europe)).fits);
        let across = MapArea {
            west: 170.0,
            south: 0.0,
            east: -170.0,
            north: 10.0,
        };
        assert!(matches!(Extent::new(across, None), Err(ZoneError::BadArea)));
    }

    /// An OpenFreeMap of its own, answering by what it is asked for: its
    /// tiles' description pointing to version `v1`, each tile its own
    /// address, the rest the same; each asked for in a thread of its own.
    fn openfreemap() -> String {
        openfreemap_weighing(0)
    }

    /// The same, its vector tiles made as large as `pad` bytes more.
    fn openfreemap_weighing(pad: usize) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let base = url.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let base = base.clone();
                std::thread::spawn(move || {
                    let mut buffer = [0u8; 4096];
                    let read = std::io::Read::read(&mut stream, &mut buffer).unwrap_or(0);
                    let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
                    let path = request.split(' ').nth(1).unwrap_or("/").to_owned();
                    let body = if path == "/planet" {
                        format!(r#"{{"tiles":["{base}/planet/v1/{{z}}/{{x}}/{{y}}.pbf"]}}"#)
                    } else if path.starts_with("/planet/") {
                        format!("{path}{}", " ".repeat(pad))
                    } else {
                        path
                    };
                    let head = format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: application/x-protobuf\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = std::io::Write::write_all(&mut stream, head.as_bytes());
                    let _ = std::io::Write::write_all(&mut stream, body.as_bytes());
                });
            }
        });
        url
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "meshctl-zones-{name}-{}-{}",
            std::process::id(),
            millis()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn at(dir: &Path, openfreemap: String) -> MapTiles {
        MapTiles::with_sources(
            dir.join("cache"),
            dir.join("maps"),
            super::super::Sources {
                osm: "http://127.0.0.1:9/{z}/{x}/{y}.png".to_owned(),
                openfreemap,
                nominatim: "http://127.0.0.1:9".to_owned(),
            },
        )
    }

    #[tokio::test]
    async fn a_zone_is_downloaded_and_shown_with_no_connection() {
        let dir = folder("download");
        let tiles = at(&dir, openfreemap());
        let (told, mut hear) = tokio::sync::mpsc::unbounded_channel();
        tiles.on_event(move |event| {
            let _ = told.send(event);
        });
        let town = MapArea {
            west: -8.42,
            south: 43.36,
            east: -8.40,
            north: 43.37,
        };
        let begun = tiles
            .add_zone(MapZoneAsk {
                name: " A Coruña ".to_owned(),
                area: town,
                shape: None,
            })
            .await
            .unwrap();
        assert_eq!(begun.name, "A Coruña");
        assert_eq!(begun.state, MapZoneState::Downloading);
        assert_eq!(begun.max_zoom, MapZonePlan::MOST_ZOOM);
        // One at a time.
        assert!(matches!(
            tiles.update_zone(begun.id).await,
            Err(ZoneError::Busy)
        ));
        let ended = loop {
            match tokio::time::timeout(Duration::from_secs(30), hear.recv()).await {
                Ok(Some(MapEvent::Zone(zone))) if zone.state != MapZoneState::Downloading => {
                    break zone;
                }
                Ok(Some(_)) => {}
                other => panic!("the download did not end: {other:?}"),
            }
        };
        assert_eq!(ended.state, MapZoneState::Ready);
        assert_eq!(ended.done, ended.tiles);
        assert_eq!(ended.reached_zoom, Some(MapZonePlan::MOST_ZOOM));
        assert!(ended.bytes > 0);

        // With no connection, from the same zones: its tiles, of whatever
        // version is asked for, and what every map needs.
        let offline = at(&dir, "http://127.0.0.1:9".to_owned());
        let (_, x, _, y) = tiles_of(&town, 14);
        let (x, y) = (x, y);
        let piece = offline
            .get(Source::OpenFreeMap, &format!("planet/v9/14/{x}/{y}.pbf"))
            .await
            .unwrap();
        assert_eq!(piece.body, format!("/planet/v1/14/{x}/{y}.pbf").as_bytes());
        let style = offline
            .get(Source::OpenFreeMap, "styles/liberty")
            .await
            .unwrap();
        assert_eq!(style.body, b"/styles/liberty");
        let font = offline
            .get(Source::OpenFreeMap, "fonts/Noto Sans Bold/0-255.pbf")
            .await
            .unwrap();
        assert_eq!(font.body, b"/fonts/Noto%20Sans%20Bold/0-255.pbf");
        // Not in the zone: not had.
        assert_eq!(
            offline
                .get(Source::OpenFreeMap, "planet/v1/14/0/0.pbf")
                .await
                .unwrap_err(),
            Missing::Unreachable
        );
        assert_eq!(offline.zones().await, vec![ended.clone()]);

        tiles.remove_zone(ended.id).await.unwrap();
        assert!(tiles.zones().await.is_empty());
        assert!(!dir.join("maps/zones/1").exists());
        assert!(!dir.join("maps/common").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// How a download of a zone ends, as told.
    async fn ended(hear: &mut tokio::sync::mpsc::UnboundedReceiver<MapEvent>) -> MapZone {
        loop {
            match tokio::time::timeout(Duration::from_secs(60), hear.recv()).await {
                Ok(Some(MapEvent::Zone(zone))) if zone.state != MapZoneState::Downloading => {
                    return zone;
                }
                Ok(Some(_)) => {}
                other => panic!("the download did not end: {other:?}"),
            }
        }
    }

    #[tokio::test]
    async fn a_zone_larger_than_one_download_is_resumed() {
        let dir = folder("resumed");
        let town = MapArea {
            west: -8.42,
            south: 43.36,
            east: -8.40,
            north: 43.37,
        };
        // Tiles so large that the zone's take three times what one download
        // may fetch: three downloads, each its four at work, a few more.
        let count = u64::from(plan(&Extent::of_area(town)).tiles);
        let pad = usize::try_from(MapZonePlan::MOST_BYTES * 3 / count).unwrap();
        let tiles = at(&dir, openfreemap_weighing(pad));
        let (told, mut hear) = tokio::sync::mpsc::unbounded_channel();
        tiles.on_event(move |event| {
            let _ = told.send(event);
        });
        let begun = tiles
            .add_zone(MapZoneAsk {
                name: "A Coruña".to_owned(),
                area: town,
                shape: None,
            })
            .await
            .unwrap();
        let cut = ended(&mut hear).await;
        assert_eq!(cut.state, MapZoneState::Incomplete);
        assert!(cut.done < cut.tiles);
        assert!(cut.bytes > MapZonePlan::MOST_BYTES);
        // Resumed, what it had is kept and not counted again: each time it
        // goes on from where it was, until the end.
        let mut last = cut;
        for _ in 0..5 {
            tiles.update_zone(begun.id).await.unwrap();
            let resumed = ended(&mut hear).await;
            assert!(resumed.bytes > last.bytes, "a resumed download got nowhere");
            last = resumed;
            if last.state == MapZoneState::Ready {
                break;
            }
            assert_eq!(last.state, MapZoneState::Incomplete);
        }
        assert_eq!(last.state, MapZoneState::Ready);
        assert_eq!(last.done, last.tiles);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_zone_whose_source_fails_is_told_so() {
        let dir = folder("failed");
        let tiles = at(&dir, "http://127.0.0.1:9".to_owned());
        let (told, mut hear) = tokio::sync::mpsc::unbounded_channel();
        tiles.on_event(move |event| {
            let _ = told.send(event);
        });
        let area = MapArea {
            west: -8.42,
            south: 43.36,
            east: -8.40,
            north: 43.37,
        };
        tiles
            .add_zone(MapZoneAsk {
                name: String::new(),
                area,
                shape: None,
            })
            .await
            .unwrap();
        let ended = loop {
            match tokio::time::timeout(Duration::from_secs(30), hear.recv()).await {
                Ok(Some(MapEvent::Zone(zone))) if zone.state != MapZoneState::Downloading => {
                    break zone;
                }
                Ok(Some(_)) => {}
                other => panic!("the download did not end: {other:?}"),
            }
        };
        assert_eq!(ended.state, MapZoneState::Failed);
        assert_eq!(ended.name, "1");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_place_more_detailed_than_a_zone_is_told_apart() {
        let dir = folder("shallow");
        let zones = Zones::new(dir.clone(), String::new());
        let area = MapArea {
            west: -8.42,
            south: 43.36,
            east: -8.40,
            north: 43.37,
        };
        let zone = MapZone {
            id: 1,
            name: "A Coruña".to_owned(),
            area,
            shape: None,
            max_zoom: 14,
            reached_zoom: Some(12),
            state: MapZoneState::Incomplete,
            done: 0,
            tiles: 0,
            bytes: 0,
            created_at: 0,
            updated_at: 0,
        };
        zones.keep(&zone).unwrap();
        let (x, _, y, _) = tiles_of(&area, 12);
        let tile = tile_path(&zones.zone_dir(1), 12, x, y);
        std::fs::create_dir_all(tile.parent().unwrap()).unwrap();
        std::fs::write(&tile, b"tile").unwrap();
        // Its place, more detailed than it took in full: told apart.
        assert!(zones.shallow(13, x * 2, y * 2 + 1));
        assert!(zones.shallow(14, x * 4 + 3, y * 4));
        // As detailed as it took, or less: not.
        assert!(!zones.shallow(12, x, y));
        assert!(!zones.shallow(11, x / 2, y / 2));
        // Elsewhere: not.
        assert!(!zones.shallow(14, (x + 1) * 4, y * 4));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_download_stopped_short_reaches_the_zooms_it_took_in_full() {
        let town = MapArea {
            west: -8.45,
            south: 43.33,
            east: -8.38,
            north: 43.38,
        };
        let town = Extent::of_area(town);
        let relief: usize = (0..=6).map(|z| count_at(&town, z) as usize).sum();
        let to = |zoom: u32| -> usize { (0..=zoom).map(|z| count_at(&town, z) as usize).sum() };
        assert_eq!(reached(&town, 14, relief, relief), None);
        assert_eq!(reached(&town, 14, relief + to(10), relief), Some(10));
        assert_eq!(reached(&town, 14, relief + to(10) + 1, relief), Some(10));
        assert_eq!(reached(&town, 14, relief + to(14), relief), Some(14));
    }

    #[test]
    fn the_tiles_version_is_read_from_their_description() {
        let description =
            br#"{"tiles":["https://tiles.openfreemap.org/planet/20261122_124456_pt/{z}/{x}/{y}.pbf"]}"#;
        assert_eq!(planet_version(description).unwrap(), "20261122_124456_pt");
        assert!(planet_version(br#"{"tiles":["https://x/planet/../{z}"]}"#).is_err());
    }

    #[test]
    fn places_are_read_with_their_area_and_outline() {
        let body = br#"[{"display_name":"A Coruna, Galicia, Spain","addresstype":"city",
            "boundingbox":["43.30","43.40","-8.50","-8.35"],
            "geojson":{"type":"Polygon","coordinates":[[[-8.5,43.3],[-8.35,43.3],[-8.35,43.4],[-8.5,43.3]]]}},
            {"display_name":"A point","boundingbox":["1","2","3","4"],
            "geojson":{"type":"Point","coordinates":[3,1]}}]"#;
        let found = places(body).unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].area.west, -8.5);
        assert_eq!(found[0].area.north, 43.40);
        assert!(found[0].outline.is_some());
        assert!(found[1].outline.is_none());
        assert_eq!(found[0].kind.as_deref(), Some("city"));
        assert_eq!(found[1].kind, None);
    }
}
