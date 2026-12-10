// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The maps' tiles, fetched for the panel and kept on disk, so that a map
//! seen before is there again when the Internet is not, for a while.
//!
//! Two sources: OpenStreetMap's own tiles, pictures, and OpenFreeMap's
//! vector maps, with their styles, fonts and icons. Each is kept as HTTP
//! caching says: fresh while its answer says, asked again then, with what
//! it was told to tell it apart (`ETag`, `Last-Modified`). When the source
//! cannot be reached, OpenStreetMap's are given as kept only as long as
//! their `stale-if-error` allows, as its usage policy asks; OpenFreeMap's,
//! which allows maps to be kept offline, for as long as they are kept.
//!
//! What is kept takes no more room than it is let: the least lately used
//! go first. With no room at all, nothing is kept and each is fetched.
//! `MESHCTL_OSM_URL` and `MESHCTL_OPENFREEMAP_URL` give other sources of
//! the same, as OpenStreetMap asks that its own can be changed.
//!
//! Apart from that, zones of OpenFreeMap's vector maps downloaded as asked,
//! to be seen with no connection: see [`zones`].

mod zones;

pub use zones::{Extent, ZoneError, plan};

use anyhow::{Context, Result, anyhow};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::sync::Semaphore;

/// OpenStreetMap's own tiles.
const OSM_URL: &str = "https://tile.openstreetmap.org/{z}/{x}/{y}.png";
/// OpenFreeMap's, everything under it.
const OPENFREEMAP_URL: &str = "https://tiles.openfreemap.org";
/// How it introduces itself, as both ask: its name, its version, where it
/// is from.
const AGENT: &str = concat!(
    "meshctl/",
    env!("CARGO_PKG_VERSION"),
    " (+https://meshctl.ogarcia.me)"
);
/// Fetched at a time, as OpenFreeMap asks at most.
const AT_ONCE: usize = 4;
/// How long an answer is waited for.
const WAIT: Duration = Duration::from_secs(20);
/// How often, at most, a source not reached is asked again as the maps ask
/// for something, to know when it is back: one move of a map asks for many.
const PROBE: Duration = Duration::from_secs(5);
/// The most anything fetched may weigh: tiles, styles, fonts and icons are
/// far less.
const MOST: u64 = 8 << 20;
/// How long one is kept fresh when its answer does not say, as
/// OpenStreetMap asks at least: a week.
const WEEK: i64 = 7 * 24 * 3600;
/// The room kept for them until something else is set.
pub const DEFAULT_LIMIT: u64 = meshctl_api::MapCache::DEFAULT;

/// What those who show the maps are told of, as it happens.
#[derive(Debug, Clone)]
pub enum MapEvent {
    /// The sources started or stopped being reached.
    Reachable(bool),
    /// A zone was begun, went on or ended.
    Zone(meshctl_api::MapZone),
    /// A zone was removed.
    ZoneGone(u32),
}

/// Where a map's tiles come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Osm,
    OpenFreeMap,
}

impl Source {
    fn folder(self) -> &'static str {
        match self {
            Self::Osm => "osm",
            Self::OpenFreeMap => "openfreemap",
        }
    }
}

/// Something of a map, as fetched or as kept.
#[derive(Debug, Clone)]
pub struct Piece {
    pub body: Vec<u8>,
    pub content_type: String,
}

/// Why something of a map could not be given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    /// Not something of a map from there.
    BadPath,
    /// Its source has no such thing.
    NotFound,
    /// Its source could not be reached, and it is not kept, or no longer
    /// to be given as kept.
    Unreachable,
    /// A vector tile, as `Unreachable`, where a zone downloaded has the
    /// same place with less detail.
    Shallow,
}

/// What is known of one kept, beside it.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Meta {
    content_type: String,
    /// Until when it is fresh, in seconds since the epoch.
    fresh_until: i64,
    /// Until when it may be given while its source cannot be reached; none
    /// for as long as it is kept.
    stale_until: Option<i64>,
    #[serde(default)]
    etag: Option<String>,
    #[serde(default)]
    last_modified: Option<String>,
}

/// What is kept, how much room each takes and when it was last used, to
/// let the least lately used go first.
#[derive(Default)]
struct Index {
    read: bool,
    entries: HashMap<PathBuf, (u64, i64)>,
    total: u64,
}

impl Index {
    fn put(&mut self, path: PathBuf, size: u64, used: i64) {
        if let Some((before, _)) = self.entries.insert(path, (size, used)) {
            self.total -= before;
        }
        self.total += size;
    }

    fn touch(&mut self, path: &Path, used: i64) {
        if let Some((_, at)) = self.entries.get_mut(path) {
            *at = used;
        }
    }

    fn remove(&mut self, path: &Path) {
        if let Some((size, _)) = self.entries.remove(path) {
            self.total -= size;
        }
    }

    /// Those to let go for the rest to fit in `limit`, the least lately
    /// used first, down to nine tenths of it, not to be at it again soon.
    fn over(&self, limit: u64) -> Vec<PathBuf> {
        if self.total <= limit {
            return Vec::new();
        }
        let target = limit / 10 * 9;
        let mut by_use: Vec<_> = self.entries.iter().collect();
        by_use.sort_by_key(|(_, (_, used))| *used);
        let mut total = self.total;
        let mut gone = Vec::new();
        for (path, (size, _)) in by_use {
            if total <= target {
                break;
            }
            total -= size;
            gone.push(path.clone());
        }
        gone
    }
}

/// Where the maps come from: OpenStreetMap's tiles as a template with
/// `{z}`, `{x}` and `{y}`; OpenFreeMap's as the address everything is
/// under; places searched by name at a Nominatim.
pub struct Sources {
    pub osm: String,
    pub openfreemap: String,
    pub nominatim: String,
}

/// The maps' tiles, fetched and kept.
#[derive(Clone)]
pub struct MapTiles {
    inner: Arc<Inner>,
}

struct Inner {
    dir: PathBuf,
    osm_url: String,
    openfreemap_url: String,
    agent: ureq::Agent,
    limit: AtomicU64,
    index: Mutex<Index>,
    /// Those being fetched, so that one asked for twice at once is fetched
    /// once.
    fetching: tokio::sync::Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>,
    at_once: Semaphore,
    /// Whether the sources were last reached: taken to be, until asked.
    reachable: AtomicBool,
    /// Who is told as that changes, and of the zones.
    tell: OnceLock<Box<dyn Fn(MapEvent) + Send + Sync>>,
    /// The zones downloaded.
    zones: zones::Zones,
    /// What was last asked of a source that could not be reached: asked
    /// again, now and then, until it answers.
    tried: Mutex<Option<String>>,
    /// When that was last asked again, in seconds.
    probed: Mutex<i64>,
}

impl MapTiles {
    /// What is kept as seen in one directory of its own, the zones in
    /// another, each made when first needed; from the sources the
    /// environment says, or the usual ones.
    pub fn new(dir: PathBuf, zones: PathBuf) -> Self {
        let from_env = |name: &str, default: &str| {
            std::env::var(name)
                .ok()
                .filter(|url| !url.trim().is_empty())
                .unwrap_or_else(|| default.to_owned())
        };
        Self::with_sources(
            dir,
            zones,
            Sources {
                osm: from_env("MESHCTL_OSM_URL", OSM_URL),
                openfreemap: from_env("MESHCTL_OPENFREEMAP_URL", OPENFREEMAP_URL),
                nominatim: from_env("MESHCTL_NOMINATIM_URL", zones::NOMINATIM_URL),
            },
        )
    }

    /// The same, from the sources given.
    pub fn with_sources(dir: PathBuf, zones: PathBuf, sources: Sources) -> Self {
        let Sources {
            osm: osm_url,
            openfreemap: openfreemap_url,
            nominatim,
        } = sources;
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(WAIT))
            .user_agent(AGENT)
            // A 304 or a 404 is an answer, not a failure.
            .http_status_as_error(false)
            .build();
        Self {
            inner: Arc::new(Inner {
                dir,
                osm_url,
                openfreemap_url: openfreemap_url.trim_end_matches('/').to_owned(),
                agent: config.into(),
                limit: AtomicU64::new(DEFAULT_LIMIT),
                index: Mutex::default(),
                fetching: tokio::sync::Mutex::default(),
                at_once: Semaphore::new(AT_ONCE),
                reachable: AtomicBool::new(true),
                tell: OnceLock::new(),
                zones: zones::Zones::new(zones, nominatim),
                tried: Mutex::new(None),
                probed: Mutex::new(0),
            }),
        }
    }

    /// The most room they may take, in bytes; none kept with none. Those
    /// over it go at once.
    pub async fn set_limit(&self, limit: u64) {
        self.inner.limit.store(limit, Ordering::Relaxed);
        if limit == 0 {
            let _ = self.clear().await;
        } else {
            self.read_index().await;
            self.trim().await;
        }
    }

    pub fn limit(&self) -> u64 {
        self.inner.limit.load(Ordering::Relaxed)
    }

    /// The room what is kept takes, in bytes.
    pub async fn bytes(&self) -> u64 {
        self.read_index().await;
        self.inner.index.lock().map_or(0, |index| index.total)
    }

    /// Forgets everything kept.
    pub async fn clear(&self) -> Result<()> {
        if let Ok(mut index) = self.inner.index.lock() {
            *index = Index {
                read: true,
                ..Index::default()
            };
        }
        let dir = self.inner.dir.clone();
        tokio::task::spawn_blocking(move || match std::fs::remove_dir_all(&dir) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => {
                Err(err).with_context(|| format!("cannot remove {}", dir.display()))
            }
            _ => Ok(()),
        })
        .await?
    }

    /// Something of a map: kept and fresh, else fetched, else kept if it
    /// may be given so.
    pub async fn get(&self, source: Source, path: &str) -> Result<Piece, Missing> {
        let (relative, url) = self.address(source, path).ok_or(Missing::BadPath)?;
        // A vector tile of a zone downloaded: as downloaded, asking nothing.
        if let Some((z, x, y)) = planet_tile(&relative)
            && let Some(piece) = self.zone_tile(z, x, y).await
        {
            return Ok(piece);
        }
        match self.kept_else_fetched(source, &relative, url).await {
            // A zone's place, more detailed than it was downloaded: said so.
            Err(Missing::Unreachable)
                if let Some((z, x, y)) = planet_tile(&relative)
                    && self.zone_shallow(z, x, y).await =>
            {
                Err(Missing::Shallow)
            }
            // What every map needs, as a style or a font, downloaded with
            // the zones: when there is no other.
            Err(Missing::Unreachable) if source == Source::OpenFreeMap => self
                .zone_common(&relative)
                .await
                .ok_or(Missing::Unreachable),
            got => got,
        }
    }

    async fn kept_else_fetched(
        &self,
        source: Source,
        relative: &Path,
        url: String,
    ) -> Result<Piece, Missing> {
        let relative = relative.to_owned();
        self.probe();
        if self.limit() == 0 {
            let _permit = self
                .inner
                .at_once
                .acquire()
                .await
                .map_err(|_| Missing::Unreachable)?;
            let agent = self.inner.agent.clone();
            let tried = url.clone();
            let fetched = tokio::task::spawn_blocking(move || fetch(&agent, &url, None)).await;
            if let Ok(fetched) = &fetched {
                self.reached(fetched.is_ok(), &tried);
            }
            return match fetched {
                Ok(Ok(Fetched::Fresh(piece, _))) => Ok(piece),
                Ok(Ok(Fetched::NotFound)) => Err(Missing::NotFound),
                _ => Err(Missing::Unreachable),
            };
        }
        self.read_index().await;
        let gate = self
            .inner
            .fetching
            .lock()
            .await
            .entry(relative.clone())
            .or_default()
            .clone();
        let got = {
            let _fetching = gate.lock().await;
            self.kept_or_fetched(source, &relative, url).await
        };
        self.inner.fetching.lock().await.remove(&relative);
        got
    }

    /// Who is told when the sources start or stop being reached, and of
    /// the zones: once, as it starts.
    pub fn on_event(&self, tell: impl Fn(MapEvent) + Send + Sync + 'static) {
        let _ = self.inner.tell.set(Box::new(tell));
    }

    fn tell(&self, event: MapEvent) {
        if let Some(tell) = self.inner.tell.get() {
            tell(event);
        }
    }

    /// Whether the sources were last reached.
    pub fn reachable(&self) -> bool {
        self.inner.reachable.load(Ordering::Relaxed)
    }

    /// A source answered, or could not be reached as `url` was asked: told
    /// as it changes.
    fn reached(&self, now: bool, url: &str) {
        if !now {
            *self.inner.tried.lock().expect("tried") = Some(url.to_owned());
        }
        if self.inner.reachable.swap(now, Ordering::Relaxed) != now {
            self.tell(MapEvent::Reachable(now));
        }
    }

    /// The maps ask for something while the sources are not reached: what
    /// last failed is asked again, aside, now and then, so that the
    /// connection back is known even if what they ask for now is kept.
    /// Nothing is asked while the maps ask for nothing.
    fn probe(&self) {
        if self.reachable() {
            return;
        }
        let Some(url) = self.inner.tried.lock().expect("tried").clone() else {
            return;
        };
        {
            let now = now();
            let mut probed = self.inner.probed.lock().expect("probed");
            if now - *probed < PROBE.as_secs() as i64 {
                return;
            }
            *probed = now;
        }
        let tiles = self.clone();
        tokio::spawn(async move {
            let agent = tiles.inner.agent.clone();
            let asked = url.clone();
            if let Ok(fetched) =
                tokio::task::spawn_blocking(move || fetch(&agent, &asked, None)).await
            {
                tiles.reached(fetched.is_ok(), &url);
            }
        });
    }

    async fn kept_or_fetched(
        &self,
        source: Source,
        relative: &Path,
        url: String,
    ) -> Result<Piece, Missing> {
        let now = now();
        let data = self.inner.dir.join(data_path(relative));
        let meta = self.inner.dir.join(meta_path(relative));
        let kept = {
            let (data, meta) = (data.clone(), meta.clone());
            tokio::task::spawn_blocking(move || read_kept(&data, &meta))
                .await
                .ok()
                .flatten()
        };
        if let Some((piece, meta)) = &kept
            && now < meta.fresh_until
        {
            self.touch(relative, now);
            return Ok(piece.clone());
        }
        let asked = kept.as_ref().map(|(_, meta)| meta.clone());
        let tried = url.clone();
        let fetched = {
            let _permit = self
                .inner
                .at_once
                .acquire()
                .await
                .map_err(|_| Missing::Unreachable)?;
            let agent = self.inner.agent.clone();
            tokio::task::spawn_blocking(move || fetch(&agent, &url, asked.as_ref()))
                .await
                .map_err(|_| Missing::Unreachable)?
        };
        self.reached(fetched.is_ok(), &tried);
        match fetched {
            Ok(Fetched::Fresh(piece, caching)) => {
                let meta_now = caching.meta(source, now, piece.content_type.clone());
                self.keep(relative, &data, &meta, &piece, &meta_now).await;
                Ok(piece)
            }
            Ok(Fetched::Unchanged(caching)) => {
                let Some((piece, before)) = kept else {
                    return Err(Missing::Unreachable);
                };
                let mut meta_now = caching.meta(source, now, piece.content_type.clone());
                meta_now.etag = meta_now.etag.or(before.etag);
                meta_now.last_modified = meta_now.last_modified.or(before.last_modified);
                self.keep(relative, &data, &meta, &piece, &meta_now).await;
                Ok(piece)
            }
            Ok(Fetched::NotFound) => Err(Missing::NotFound),
            Err(err) => {
                tracing::debug!(error = format_args!("{err:#}"), "a map tile not fetched");
                match kept {
                    Some((piece, meta)) if meta.stale_until.is_none_or(|until| now < until) => {
                        self.touch(relative, now);
                        Ok(piece)
                    }
                    // A vector tile of the week before, kept, rather than
                    // none: the tiles are the same but for what changed.
                    _ => self
                        .any_version(source, relative)
                        .await
                        .ok_or(Missing::Unreachable),
                }
            }
        }
    }

    /// For one of OpenFreeMap's vector tiles not kept, the same tile of
    /// another of its weekly versions, if one is.
    async fn any_version(&self, source: Source, relative: &Path) -> Option<Piece> {
        if source != Source::OpenFreeMap {
            return None;
        }
        let parts: Vec<_> = relative.iter().collect();
        let [_, planet, _, z, x, y] = parts.as_slice() else {
            return None;
        };
        if *planet != "planet" {
            return None;
        }
        let versions = self
            .inner
            .dir
            .join(Source::OpenFreeMap.folder())
            .join("planet");
        let tile = PathBuf::from(z).join(x).join(y);
        tokio::task::spawn_blocking(move || {
            std::fs::read_dir(&versions)
                .ok()?
                .flatten()
                .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
                .find_map(|entry| {
                    let relative = entry.path().join(&tile);
                    read_kept(&data_path(&relative), &meta_path(&relative))
                })
                .map(|(piece, _)| piece)
        })
        .await
        .ok()
        .flatten()
    }

    /// Where something of a map is kept, under the directory, and where it
    /// is fetched from; none if it is not something of a map.
    fn address(&self, source: Source, path: &str) -> Option<(PathBuf, String)> {
        match source {
            Source::Osm => {
                let (z, x, y) = tile(path.strip_suffix(".png").unwrap_or(path))?;
                let url = self
                    .inner
                    .osm_url
                    .replace("{z}", &z.to_string())
                    .replace("{x}", &x.to_string())
                    .replace("{y}", &y.to_string());
                let relative = PathBuf::from(source.folder())
                    .join(z.to_string())
                    .join(x.to_string())
                    .join(format!("{y}.png"));
                Some((relative, url))
            }
            Source::OpenFreeMap => {
                let segments = openfreemap_path(path)?;
                let url = format!(
                    "{}/{}",
                    self.inner.openfreemap_url,
                    segments
                        .iter()
                        .map(|s| s.replace(' ', "%20"))
                        .collect::<Vec<_>>()
                        .join("/")
                );
                let mut relative = PathBuf::from(source.folder());
                relative.extend(&segments);
                Some((relative, url))
            }
        }
    }

    /// Reads what is kept, once, to know the room it takes.
    async fn read_index(&self) {
        if self.inner.index.lock().is_ok_and(|index| index.read) {
            return;
        }
        let dir = self.inner.dir.clone();
        let entries = tokio::task::spawn_blocking(move || {
            let mut entries = Vec::new();
            walk(&dir, &dir, &mut entries);
            entries
        })
        .await
        .unwrap_or_default();
        if let Ok(mut index) = self.inner.index.lock()
            && !index.read
        {
            for (path, size, used) in entries {
                index.put(path, size, used);
            }
            index.read = true;
        }
    }

    fn touch(&self, relative: &Path, now: i64) {
        if let Ok(mut index) = self.inner.index.lock() {
            index.touch(relative, now);
        }
    }

    async fn keep(&self, relative: &Path, data: &Path, meta: &Path, piece: &Piece, about: &Meta) {
        let (data, meta, body) = (data.to_owned(), meta.to_owned(), piece.body.clone());
        let about = serde_json::to_vec(about).unwrap_or_default();
        let size = (body.len() + about.len()) as u64;
        let written = tokio::task::spawn_blocking(move || {
            write(&data, &body)?;
            write(&meta, &about)
        })
        .await;
        match written {
            Ok(Ok(())) => {
                if let Ok(mut index) = self.inner.index.lock() {
                    index.put(relative.to_owned(), size, now());
                }
                self.trim().await;
            }
            Ok(Err(err)) => tracing::warn!(error = format_args!("{err:#}"), "a map tile not kept"),
            Err(_) => {}
        }
    }

    /// Lets the least lately used go, for the rest to fit.
    async fn trim(&self) {
        let limit = self.limit();
        let gone = match self.inner.index.lock() {
            Ok(mut index) => {
                let gone = index.over(limit);
                for path in &gone {
                    index.remove(path);
                }
                gone
            }
            Err(_) => return,
        };
        if gone.is_empty() {
            return;
        }
        let dir = self.inner.dir.clone();
        let _ = tokio::task::spawn_blocking(move || {
            for relative in gone {
                let _ = std::fs::remove_file(dir.join(data_path(&relative)));
                let _ = std::fs::remove_file(dir.join(meta_path(&relative)));
            }
        })
        .await;
    }
}

/// How an answer said it may be kept.
#[derive(Debug, Default, Clone, PartialEq)]
struct Caching {
    max_age: Option<i64>,
    stale_if_error: Option<i64>,
    no_store: bool,
    etag: Option<String>,
    last_modified: Option<String>,
}

impl Caching {
    /// What is kept of it, fetched `now`: OpenStreetMap's given while its
    /// source cannot be reached only as long as it says; OpenFreeMap's for
    /// as long as it is kept.
    fn meta(&self, source: Source, now: i64, content_type: String) -> Meta {
        let fresh_for = if self.no_store {
            0
        } else {
            self.max_age.unwrap_or(WEEK)
        };
        let fresh_until = now.saturating_add(fresh_for);
        let stale_until = match source {
            Source::Osm => Some(fresh_until.saturating_add(self.stale_if_error.unwrap_or(0))),
            Source::OpenFreeMap => None,
        };
        Meta {
            content_type,
            fresh_until,
            stale_until,
            etag: self.etag.clone(),
            last_modified: self.last_modified.clone(),
        }
    }
}

/// Reads `Cache-Control`'s values that matter here.
fn caching(
    cache_control: Option<&str>,
    etag: Option<&str>,
    last_modified: Option<&str>,
) -> Caching {
    let mut caching = Caching {
        etag: etag.map(str::to_owned),
        last_modified: last_modified.map(str::to_owned),
        ..Caching::default()
    };
    for part in cache_control.unwrap_or_default().split(',') {
        let part = part.trim().to_ascii_lowercase();
        let (name, value) = part.split_once('=').unwrap_or((&part, ""));
        let seconds = value.trim_matches('"').parse::<i64>().ok();
        match name.trim() {
            "max-age" => caching.max_age = seconds,
            "stale-if-error" => caching.stale_if_error = seconds,
            "no-store" | "no-cache" => caching.no_store = true,
            _ => {}
        }
    }
    caching
}

enum Fetched {
    Fresh(Piece, Caching),
    Unchanged(Caching),
    NotFound,
}

/// Asks for it, telling what is kept of it, if anything, for the source to
/// say it did not change.
fn fetch(agent: &ureq::Agent, url: &str, kept: Option<&Meta>) -> Result<Fetched> {
    let mut request = agent.get(url);
    if let Some(kept) = kept {
        if let Some(etag) = &kept.etag {
            request = request.header("If-None-Match", etag);
        }
        if let Some(modified) = &kept.last_modified {
            request = request.header("If-Modified-Since", modified);
        }
    }
    let mut answer = request
        .call()
        .with_context(|| format!("cannot fetch {url}"))?;
    let header = |name: &str| {
        answer
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
    };
    let caching = caching(
        header("cache-control").as_deref(),
        header("etag").as_deref(),
        header("last-modified").as_deref(),
    );
    let content_type = header("content-type").unwrap_or_else(|| "application/octet-stream".into());
    match answer.status().as_u16() {
        200 => {
            let mut body = Vec::new();
            answer
                .body_mut()
                .as_reader()
                .take(MOST + 1)
                .read_to_end(&mut body)
                .with_context(|| format!("cannot read {url}"))?;
            if body.len() as u64 > MOST {
                return Err(anyhow!("{url} is too large"));
            }
            Ok(Fetched::Fresh(Piece { body, content_type }, caching))
        }
        304 => Ok(Fetched::Unchanged(caching)),
        // OpenFreeMap answers 204 for a tile with nothing in it.
        204 => Ok(Fetched::Fresh(
            Piece {
                body: Vec::new(),
                content_type,
            },
            caching,
        )),
        404 | 410 => Ok(Fetched::NotFound),
        status => Err(anyhow!("{url} answered {status}")),
    }
}

/// The zoom, column and row of one of OpenFreeMap's vector tiles, by where
/// it is kept: `openfreemap/planet/<version>/z/x/y.pbf`.
fn planet_tile(relative: &Path) -> Option<(u32, u32, u32)> {
    let parts: Vec<_> = relative.iter().filter_map(|p| p.to_str()).collect();
    let ["openfreemap", "planet", _, z, x, y] = parts.as_slice() else {
        return None;
    };
    tile(&format!("{z}/{x}/{}", y.strip_suffix(".pbf").unwrap_or(y)))
}

/// A tile's zoom, column and row, as `z/x/y`, within the world.
fn tile(path: &str) -> Option<(u32, u32, u32)> {
    let mut parts = path.split('/');
    let z: u32 = parts.next()?.parse().ok()?;
    let x: u32 = parts.next()?.parse().ok()?;
    let y: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || z > 22 {
        return None;
    }
    let n = 1u32 << z;
    (x < n && y < n).then_some((z, x, y))
}

/// The parts of a path to something of OpenFreeMap's, if it is one of
/// what its maps ask for: their styles, the tiles' description, the tiles,
/// fonts, icons and shaded relief. Nothing else is asked for through here.
fn openfreemap_path(path: &str) -> Option<Vec<String>> {
    let segments: Vec<String> = path.split('/').map(str::to_owned).collect();
    let fine = |s: &str| {
        !s.is_empty()
            && s != "."
            && s != ".."
            && s.len() <= 100
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || " _.,@-".contains(c))
    };
    if !segments.iter().all(|s| fine(s)) {
        return None;
    }
    let first = segments.first()?.as_str();
    let fits = match (first, segments.len()) {
        ("styles", 2) | ("planet", 1) | ("fonts", 3) | ("sprites", 3) => true,
        ("planet", 5) => tile(&segments[2..].join("/").replace(".pbf", "")).is_some(),
        ("natural_earth", 5) => tile(&segments[2..].join("/").replace(".png", "")).is_some(),
        _ => false,
    };
    fits.then_some(segments)
}

fn data_path(relative: &Path) -> PathBuf {
    suffixed(relative, ".data")
}

fn meta_path(relative: &Path) -> PathBuf {
    suffixed(relative, ".meta")
}

/// The path with something after its name, its extension or not: a name
/// that is also a directory's, as `planet` is, kept apart from it.
fn suffixed(relative: &Path, suffix: &str) -> PathBuf {
    let mut name = relative.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

fn read_kept(data: &Path, meta: &Path) -> Option<(Piece, Meta)> {
    let meta: Meta = serde_json::from_slice(&std::fs::read(meta).ok()?).ok()?;
    let body = std::fs::read(data).ok()?;
    Some((
        Piece {
            body,
            content_type: meta.content_type.clone(),
        },
        meta,
    ))
}

fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| anyhow!("no directory for {}", path.display()))?;
    std::fs::create_dir_all(dir).with_context(|| format!("cannot make {}", dir.display()))?;
    let mut partial = path.as_os_str().to_owned();
    partial.push(".part");
    std::fs::write(&partial, bytes).with_context(|| format!("cannot write {}", path.display()))?;
    std::fs::rename(&partial, path).with_context(|| format!("cannot keep {}", path.display()))
}

/// Everything kept under `dir`, each by the path it is asked by, with the
/// room it and what is known of it take, and when it was last written.
fn walk(root: &Path, dir: &Path, entries: &mut Vec<(PathBuf, u64, i64)>) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in read.flatten() {
        let path = entry.path();
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => walk(root, &path, entries),
            Ok(_) => {
                let Some(name) = path.to_str().and_then(|p| p.strip_suffix(".data")) else {
                    continue;
                };
                let data = entry.metadata().ok();
                let meta = std::fs::metadata(format!("{name}.meta")).ok();
                let size = data.as_ref().map_or(0, std::fs::Metadata::len)
                    + meta.as_ref().map_or(0, std::fs::Metadata::len);
                let used = data
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs() as i64);
                if let Ok(relative) = Path::new(name).strip_prefix(root) {
                    entries.push((relative.to_owned(), size, used));
                }
            }
            Err(_) => {}
        }
    }
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tiles kept in `dir`, their zones beside it, from those sources.
    fn tiles_at(dir: PathBuf, osm: String, openfreemap: String) -> MapTiles {
        let zones = dir.with_extension("zones");
        MapTiles::with_sources(
            dir,
            zones,
            Sources {
                osm,
                openfreemap,
                nominatim: "http://127.0.0.1:9".to_owned(),
            },
        )
    }

    #[test]
    fn cache_control_is_read() {
        let c = caching(
            Some("max-age=89321, stale-while-revalidate=604800, stale-if-error=604800"),
            Some("\"ef52\""),
            None,
        );
        assert_eq!(c.max_age, Some(89321));
        assert_eq!(c.stale_if_error, Some(604_800));
        assert!(!c.no_store);
        assert_eq!(c.etag.as_deref(), Some("\"ef52\""));
        assert!(caching(Some("no-cache"), None, None).no_store);
    }

    #[test]
    fn osm_is_given_stale_only_as_long_as_it_says() {
        let c = caching(Some("max-age=100, stale-if-error=50"), None, None);
        let meta = c.meta(Source::Osm, 1000, "image/png".into());
        assert_eq!(meta.fresh_until, 1100);
        assert_eq!(meta.stale_until, Some(1150));
        // Saying nothing: a week fresh, and no more.
        let meta = caching(None, None, None).meta(Source::Osm, 0, String::new());
        assert_eq!(meta.fresh_until, WEEK);
        assert_eq!(meta.stale_until, Some(WEEK));
        // OpenFreeMap's, for as long as they are kept.
        let meta = c.meta(Source::OpenFreeMap, 1000, String::new());
        assert_eq!(meta.stale_until, None);
    }

    #[test]
    fn only_what_maps_ask_for_is_fetched() {
        let tiles = tiles_at(
            PathBuf::from("/kept"),
            "https://osm.test/{z}/{x}/{y}.png".into(),
            "https://ofm.test/".into(),
        );
        let (relative, url) = tiles.address(Source::Osm, "12/1975/1486.png").unwrap();
        assert_eq!(url, "https://osm.test/12/1975/1486.png");
        assert_eq!(relative, PathBuf::from("osm/12/1975/1486.png"));
        assert!(tiles.address(Source::Osm, "2/4/0.png").is_none());
        assert!(tiles.address(Source::Osm, "../etc/passwd").is_none());

        let ok = [
            "styles/liberty",
            "planet",
            "planet/20261122_124456_pt/12/1975/1486.pbf",
            "fonts/Noto Sans Regular/0-255.pbf",
            "sprites/ofm_f384/ofm@2x.json",
            "natural_earth/ne2sr/3/4/2.png",
        ];
        for path in ok {
            assert!(tiles.address(Source::OpenFreeMap, path).is_some(), "{path}");
        }
        let (_, url) = tiles
            .address(Source::OpenFreeMap, "fonts/Noto Sans Regular/0-255.pbf")
            .unwrap();
        assert_eq!(
            url,
            "https://ofm.test/fonts/Noto%20Sans%20Regular/0-255.pbf"
        );
        let bad = [
            "styles/../../etc",
            "styles",
            "other/thing",
            "planet/v/99/0/0.pbf",
            "fonts/a/b/c.pbf",
            "styles/a?b",
        ];
        for path in bad {
            assert!(tiles.address(Source::OpenFreeMap, path).is_none(), "{path}");
        }
    }

    #[test]
    fn the_least_lately_used_go_first() {
        let mut index = Index::default();
        index.put("a".into(), 40, 1);
        index.put("b".into(), 40, 3);
        index.put("c".into(), 40, 2);
        assert_eq!(index.total, 120);
        assert!(index.over(200).is_empty());
        // Down to 90 of 100: the least lately used is enough.
        assert_eq!(index.over(100), vec![PathBuf::from("a")]);
        // Down to 45 of 50: two of them.
        assert_eq!(index.over(50), vec![PathBuf::from("a"), PathBuf::from("c")]);
        index.touch(Path::new("a"), 9);
        assert_eq!(index.over(100), vec![PathBuf::from("c")]);
        index.put("a".into(), 10, 9);
        assert_eq!(index.total, 90);
    }

    /// An answer of a source: its status, its headers and its body.
    type Answer = (&'static str, Vec<(&'static str, &'static str)>, Vec<u8>);

    /// A source answering what it is asked for, from a thread of its own,
    /// counting how often it is asked.
    fn source(answers: Vec<Answer>) -> (String, Arc<AtomicU64>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let asked = Arc::new(AtomicU64::new(0));
        let count = asked.clone();
        std::thread::spawn(move || {
            let mut answers = answers.into_iter();
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut buffer = [0u8; 4096];
                let _ = std::io::Read::read(&mut stream, &mut buffer);
                count.fetch_add(1, Ordering::Relaxed);
                let Some((status, headers, body)) = answers.next() else {
                    break;
                };
                let mut head = format!(
                    "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n",
                    body.len()
                );
                for (name, value) in headers {
                    head.push_str(&format!("{name}: {value}\r\n"));
                }
                head.push_str("\r\n");
                let _ = std::io::Write::write_all(&mut stream, head.as_bytes());
                let _ = std::io::Write::write_all(&mut stream, &body);
            }
        });
        (format!("http://{address}"), asked)
    }

    fn dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("meshctl-map-tiles-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[tokio::test]
    async fn kept_tiles_are_given_again_and_while_the_source_fails() {
        let (url, asked) = source(vec![
            (
                "200 OK",
                vec![
                    ("content-type", "image/png"),
                    ("cache-control", "max-age=0, stale-if-error=3600"),
                    ("etag", "\"one\""),
                ],
                b"png".to_vec(),
            ),
            (
                "304 Not Modified",
                vec![("cache-control", "max-age=3600")],
                Vec::new(),
            ),
            ("500 Internal Server Error", vec![], Vec::new()),
        ]);
        let folder = dir("osm");
        let tiles = tiles_at(
            folder.clone(),
            format!("{url}/{{z}}/{{x}}/{{y}}.png"),
            url.clone(),
        );
        let piece = tiles.get(Source::Osm, "1/0/1.png").await.unwrap();
        assert_eq!(piece.body, b"png");
        assert_eq!(piece.content_type, "image/png");
        // Stale at once: asked again, told it did not change.
        let piece = tiles.get(Source::Osm, "1/0/1.png").await.unwrap();
        assert_eq!(piece.body, b"png");
        assert_eq!(asked.load(Ordering::Relaxed), 2);
        // Fresh now: not asked.
        tiles.get(Source::Osm, "1/0/1.png").await.unwrap();
        assert_eq!(asked.load(Ordering::Relaxed), 2);
        assert!(tiles.bytes().await > 0);
        tiles.clear().await.unwrap();
        assert_eq!(tiles.bytes().await, 0);
        let _ = std::fs::remove_dir_all(folder);
    }

    #[tokio::test]
    async fn with_no_room_nothing_is_kept() {
        let (url, asked) = source(vec![
            (
                "200 OK",
                vec![("cache-control", "max-age=3600")],
                b"a".to_vec(),
            ),
            (
                "200 OK",
                vec![("cache-control", "max-age=3600")],
                b"b".to_vec(),
            ),
        ]);
        let folder = dir("none");
        let tiles = tiles_at(
            folder.clone(),
            format!("{url}/{{z}}/{{x}}/{{y}}.png"),
            url.clone(),
        );
        tiles.set_limit(0).await;
        assert_eq!(
            tiles.get(Source::Osm, "0/0/0.png").await.unwrap().body,
            b"a"
        );
        assert_eq!(
            tiles.get(Source::Osm, "0/0/0.png").await.unwrap().body,
            b"b"
        );
        assert_eq!(asked.load(Ordering::Relaxed), 2);
        assert!(!folder.exists());
    }

    #[tokio::test]
    async fn an_unreachable_source_with_nothing_kept_says_so() {
        let folder = dir("unreachable");
        let tiles = tiles_at(
            folder.clone(),
            "http://127.0.0.1:9/{z}/{x}/{y}.png".into(),
            "http://127.0.0.1:9".into(),
        );
        assert_eq!(
            tiles.get(Source::Osm, "0/0/0.png").await.unwrap_err(),
            Missing::Unreachable
        );
        assert_eq!(
            tiles
                .get(Source::OpenFreeMap, "styles/../x")
                .await
                .unwrap_err(),
            Missing::BadPath
        );
        let _ = std::fs::remove_dir_all(folder);
    }
}
