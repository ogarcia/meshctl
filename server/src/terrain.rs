// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! The heights of the ground, for what a radio link meets on its way.
//!
//! They come from the Terrarium tiles of elevation, PNG images where each
//! pixel's colour says its height, fetched only for where they are asked
//! for, as the map's own tiles are; kept on disk, so asked for once, and the
//! latest read kept in memory. `MESHCTL_TERRAIN_URL` gives another source
//! of the same tiles, `{z}`, `{x}` and `{y}` where each goes.

use anyhow::{Context, Result, anyhow, bail};
use std::collections::HashMap;
use std::f64::consts::PI;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Semaphore;

/// The zoom the tiles are read at: some 38 m a pixel at the equator, 28 m
/// at 43° north, about as fine as the heights they were made from.
pub const ZOOM: u32 = 12;
/// A tile's side, in pixels.
const SIZE: u32 = 256;
/// Where the tiles come from, if not told otherwise: Mapzen's, kept as
/// open data on AWS.
const DEFAULT_URL: &str = "https://s3.amazonaws.com/elevation-tiles-prod/terrarium/{z}/{x}/{y}.png";
/// The tiles read kept in memory, a quarter of a megabyte each: a coverage
/// map some 40 km across.
const KEPT: usize = 128;
/// Tiles asked for at a time.
const AT_ONCE: usize = 6;
/// How long a tile is waited for.
const WAIT: Duration = Duration::from_secs(30);
/// The most a tile may weigh; they are some 100 kB.
const TILE_MOST: u64 = 4 << 20;
/// The earth's mean radius, in metres.
pub const EARTH_RADIUS_M: f64 = 6_371_008.8;
/// The most points a profile is read at.
pub const PROFILE_MOST: usize = 2000;

/// A place, in degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub lat: f64,
    pub lon: f64,
}

impl Point {
    /// The distance to another along the earth's surface, in metres.
    pub fn distance_m(self, to: Point) -> f64 {
        let (a, b) = (self.lat.to_radians(), to.lat.to_radians());
        let half_lat = (b - a) / 2.0;
        let half_lon = (to.lon - self.lon).to_radians() / 2.0;
        let h = half_lat.sin().powi(2) + a.cos() * b.cos() * half_lon.sin().powi(2);
        2.0 * EARTH_RADIUS_M * h.sqrt().min(1.0).asin()
    }

    /// Which way another lies, in degrees from north, clockwise.
    pub fn bearing(self, to: Point) -> f64 {
        let (a, b) = (self.lat.to_radians(), to.lat.to_radians());
        let d_lon = (to.lon - self.lon).to_radians();
        let y = d_lon.sin() * b.cos();
        let x = a.cos() * b.sin() - a.sin() * b.cos() * d_lon.cos();
        y.atan2(x).to_degrees().rem_euclid(360.0)
    }

    /// The place some way off, going a way, in degrees from north, along
    /// the great circle.
    pub fn going(self, bearing: f64, distance_m: f64) -> Point {
        let delta = distance_m / EARTH_RADIUS_M;
        let way = bearing.to_radians();
        let lat = self.lat.to_radians();
        let to_lat = (lat.sin() * delta.cos() + lat.cos() * delta.sin() * way.cos()).asin();
        let to_lon = self.lon.to_radians()
            + (way.sin() * delta.sin() * lat.cos()).atan2(delta.cos() - lat.sin() * to_lat.sin());
        Point {
            lat: to_lat.to_degrees(),
            lon: (to_lon.to_degrees() + 540.0).rem_euclid(360.0) - 180.0,
        }
    }

    /// The place a fraction of the way to another, along the great circle.
    /// The ends are the places themselves, to the last bit.
    pub fn towards(self, to: Point, fraction: f64) -> Point {
        let delta = self.distance_m(to) / EARTH_RADIUS_M;
        if fraction <= 0.0 || delta < 1e-12 {
            return self;
        }
        if fraction >= 1.0 {
            return to;
        }
        let (a_lat, a_lon) = (self.lat.to_radians(), self.lon.to_radians());
        let (b_lat, b_lon) = (to.lat.to_radians(), to.lon.to_radians());
        let a = ((1.0 - fraction) * delta).sin() / delta.sin();
        let b = (fraction * delta).sin() / delta.sin();
        let x = a * a_lat.cos() * a_lon.cos() + b * b_lat.cos() * b_lon.cos();
        let y = a * a_lat.cos() * a_lon.sin() + b * b_lat.cos() * b_lon.sin();
        let z = a * a_lat.sin() + b * b_lat.sin();
        Point {
            lat: z.atan2(x.hypot(y)).to_degrees(),
            lon: y.atan2(x).to_degrees(),
        }
    }

    /// Where it falls among the pixels' centres at [`ZOOM`], counted from
    /// the top left of the world.
    fn pixel(self) -> (f64, f64) {
        let n = world_pixels();
        let x = (self.lon + 180.0) / 360.0 * n;
        // Web Mercator ends short of the poles.
        let lat = self.lat.clamp(-85.051_128_78, 85.051_128_78).to_radians();
        let y = (1.0 - (lat.tan() + 1.0 / lat.cos()).ln() / PI) / 2.0 * n;
        (x - 0.5, y - 0.5)
    }
}

/// The pixels across the world at [`ZOOM`].
fn world_pixels() -> f64 {
    f64::from(SIZE * (1 << ZOOM))
}

/// The ground between two places, at equal steps from one to the other,
/// both included.
#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub distance_m: f64,
    /// How far apart the heights are, in metres.
    pub step_m: f64,
    /// Above sea level, in metres.
    pub heights: Vec<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct TileId {
    x: u32,
    y: u32,
}

/// A tile's heights, row after row, in metres.
struct Tile(Vec<f32>);

/// The tiles read lately, the least lately read let go first.
#[derive(Default)]
struct Kept {
    tiles: HashMap<TileId, (Arc<Tile>, u64)>,
    tick: u64,
}

impl Kept {
    fn get(&mut self, id: TileId) -> Option<Arc<Tile>> {
        self.tick += 1;
        let tick = self.tick;
        self.tiles.get_mut(&id).map(|(tile, at)| {
            *at = tick;
            tile.clone()
        })
    }

    fn put(&mut self, id: TileId, tile: Arc<Tile>) {
        self.tick += 1;
        self.tiles.insert(id, (tile, self.tick));
        while self.tiles.len() > KEPT {
            let oldest = self
                .tiles
                .iter()
                .min_by_key(|(_, (_, at))| *at)
                .map(|(id, _)| *id);
            match oldest {
                Some(id) => self.tiles.remove(&id),
                None => break,
            };
        }
    }
}

/// The heights of the ground, as their tiles are fetched and kept.
#[derive(Clone)]
pub struct Terrain {
    inner: Arc<Inner>,
}

struct Inner {
    dir: PathBuf,
    url: String,
    agent: ureq::Agent,
    kept: Mutex<Kept>,
    /// The tiles being read, so that one asked for twice at once is read
    /// once.
    reading: tokio::sync::Mutex<HashMap<TileId, Arc<tokio::sync::Mutex<()>>>>,
    fetching: Semaphore,
}

impl Terrain {
    /// Tiles kept in a directory of their own, made when first needed.
    pub fn new(dir: PathBuf) -> Self {
        let url = std::env::var("MESHCTL_TERRAIN_URL")
            .ok()
            .filter(|url| !url.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_URL.to_owned());
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(WAIT))
            .user_agent(concat!(
                "meshctl/",
                env!("CARGO_PKG_VERSION"),
                " (terrain; +https://meshctl.ogarcia.me)"
            ))
            .build();
        Self {
            inner: Arc::new(Inner {
                dir,
                url,
                agent: config.into(),
                kept: Mutex::default(),
                reading: tokio::sync::Mutex::default(),
                fetching: Semaphore::new(AT_ONCE),
            }),
        }
    }

    /// The height of the ground at each place, above sea level, in metres:
    /// between the four nearest pixels.
    pub async fn heights(&self, points: &[Point]) -> Result<Vec<f64>> {
        let corners: Vec<_> = points.iter().map(|p| corners(*p)).collect();
        let mut needed: Vec<TileId> = corners
            .iter()
            .flat_map(|(pixels, _)| pixels.iter().map(|&(x, y)| tile_of(x, y)))
            .collect();
        needed.sort_by_key(|id| (id.y, id.x));
        needed.dedup();
        let mut reading = tokio::task::JoinSet::new();
        for id in needed {
            let terrain = self.clone();
            reading.spawn(async move { terrain.tile(id).await.map(|tile| (id, tile)) });
        }
        let mut tiles = HashMap::new();
        while let Some(read) = reading.join_next().await {
            let (id, tile) = read.context("a terrain tile's reading stopped")??;
            tiles.insert(id, tile);
        }
        Ok(corners
            .iter()
            .map(|(pixels, (fx, fy))| {
                let at = |i: usize| {
                    let (x, y) = pixels[i];
                    let tile = &tiles[&tile_of(x, y)];
                    f64::from(tile.0[((y % SIZE) * SIZE + x % SIZE) as usize])
                };
                let top = at(0) * (1.0 - fx) + at(1) * fx;
                let bottom = at(2) * (1.0 - fx) + at(3) * fx;
                top * (1.0 - fy) + bottom * fy
            })
            .collect())
    }

    /// The ground from one place to another, a height every `step_m` at
    /// most, and no more than [`PROFILE_MOST`] of them.
    pub async fn profile(&self, from: Point, to: Point, step_m: f64) -> Result<Profile> {
        let distance_m = from.distance_m(to);
        let wanted = (distance_m / step_m.max(1.0)).ceil();
        // Counted in whole steps, the far end on the last.
        let steps = if wanted.is_finite() && wanted >= 1.0 {
            (wanted as usize).min(PROFILE_MOST - 1)
        } else {
            1
        };
        let points: Vec<Point> = (0..=steps)
            .map(|i| from.towards(to, i as f64 / steps as f64))
            .collect();
        Ok(Profile {
            distance_m,
            step_m: distance_m / steps as f64,
            heights: self.heights(&points).await?,
        })
    }

    /// The room the tiles kept take on disk, in bytes.
    pub async fn bytes(&self) -> u64 {
        let dir = self.inner.dir.clone();
        tokio::task::spawn_blocking(move || size_of(&dir))
            .await
            .unwrap_or(0)
    }

    /// Forgets every tile kept, on disk and in memory.
    pub async fn clear(&self) -> Result<()> {
        if let Ok(mut kept) = self.inner.kept.lock() {
            *kept = Kept::default();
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

    /// A tile's heights: from memory, else from disk, else fetched and then
    /// kept on disk.
    async fn tile(&self, id: TileId) -> Result<Arc<Tile>> {
        if let Some(tile) = self.kept(id) {
            return Ok(tile);
        }
        let gate = self
            .inner
            .reading
            .lock()
            .await
            .entry(id)
            .or_default()
            .clone();
        let _reading = gate.lock().await;
        // Read meanwhile by whoever held it.
        if let Some(tile) = self.kept(id) {
            return Ok(tile);
        }
        let path = self.path(id);
        let kept = {
            let path = path.clone();
            tokio::task::spawn_blocking(move || std::fs::read(&path).ok()).await?
        };
        let tile = match kept.map(|png| decode(&png)) {
            Some(Ok(tile)) => tile,
            // Missing, or spoilt: fetched again.
            _ => {
                let _permit = self.inner.fetching.acquire().await?;
                let inner = self.inner.clone();
                tokio::task::spawn_blocking(move || {
                    let png = fetch(&inner.agent, &tile_url(&inner.url, id))?;
                    let tile = decode(&png)?;
                    keep(&path, &png)?;
                    Ok::<_, anyhow::Error>(tile)
                })
                .await??
            }
        };
        let tile = Arc::new(tile);
        if let Ok(mut kept) = self.inner.kept.lock() {
            kept.put(id, tile.clone());
        }
        self.inner.reading.lock().await.remove(&id);
        Ok(tile)
    }

    fn kept(&self, id: TileId) -> Option<Arc<Tile>> {
        self.inner.kept.lock().ok()?.get(id)
    }

    fn path(&self, id: TileId) -> PathBuf {
        self.inner
            .dir
            .join(ZOOM.to_string())
            .join(id.x.to_string())
            .join(format!("{}.png", id.y))
    }
}

/// The four pixels around a place, as whole pixels across the world, and
/// how far it lies from the first towards the others.
fn corners(point: Point) -> ([(u32, u32); 4], (f64, f64)) {
    let (x, y) = point.pixel();
    let (x0, y0) = (x.floor(), y.floor());
    let n = world_pixels();
    // Round the world sideways; not past its top or bottom.
    let across = |x: f64| x.rem_euclid(n) as u32;
    let down = |y: f64| y.clamp(0.0, n - 1.0) as u32;
    let pixels = [
        (across(x0), down(y0)),
        (across(x0 + 1.0), down(y0)),
        (across(x0), down(y0 + 1.0)),
        (across(x0 + 1.0), down(y0 + 1.0)),
    ];
    (pixels, (x - x0, y - y0))
}

fn tile_of(x: u32, y: u32) -> TileId {
    TileId {
        x: x / SIZE,
        y: y / SIZE,
    }
}

fn tile_url(template: &str, id: TileId) -> String {
    template
        .replace("{z}", &ZOOM.to_string())
        .replace("{x}", &id.x.to_string())
        .replace("{y}", &id.y.to_string())
}

fn fetch(agent: &ureq::Agent, url: &str) -> Result<Vec<u8>> {
    let mut answer = agent
        .get(url)
        .header("Accept", "image/png")
        .call()
        .with_context(|| format!("cannot fetch the terrain tile {url}"))?;
    let mut png = Vec::new();
    answer
        .body_mut()
        .as_reader()
        .take(TILE_MOST + 1)
        .read_to_end(&mut png)
        .with_context(|| format!("cannot read the terrain tile {url}"))?;
    if u64::try_from(png.len()).is_ok_and(|len| len > TILE_MOST) {
        bail!("the terrain tile {url} is too large");
    }
    Ok(png)
}

/// A tile's heights from its colours: red, green and blue, from 32768 m
/// below sea level in 1/256 m.
fn decode(png: &[u8]) -> Result<Tile> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(png));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().context("not a terrain tile")?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| anyhow!("a terrain tile too large"))?;
    let mut buffer = vec![0; size];
    let frame = reader
        .next_frame(&mut buffer)
        .context("a spoilt terrain tile")?;
    if frame.width != SIZE || frame.height != SIZE {
        bail!("a terrain tile of {}×{}", frame.width, frame.height);
    }
    let channels = match frame.color_type {
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        other => bail!("a terrain tile in {other:?}"),
    };
    let heights = buffer[..frame.buffer_size()]
        .chunks_exact(channels)
        .map(|pixel| {
            f32::from(pixel[0]) * 256.0 + f32::from(pixel[1]) + f32::from(pixel[2]) / 256.0
                - 32768.0
        })
        .collect();
    Ok(Tile(heights))
}

/// Writes a tile where it is kept, whole or not at all.
fn keep(path: &Path, png: &[u8]) -> Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| anyhow!("no directory for a terrain tile"))?;
    std::fs::create_dir_all(dir).with_context(|| format!("cannot make {}", dir.display()))?;
    let partial = path.with_extension("part");
    std::fs::write(&partial, png).with_context(|| format!("cannot write {}", partial.display()))?;
    std::fs::rename(&partial, path).with_context(|| format!("cannot keep {}", path.display()))
}

fn size_of(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| match entry.file_type() {
            Ok(kind) if kind.is_dir() => size_of(&entry.path()),
            Ok(_) => entry.metadata().map_or(0, |meta| meta.len()),
            Err(_) => 0,
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tile whose every pixel is the height given for its column and row.
    fn png_of(height: impl Fn(u32, u32) -> f64) -> Vec<u8> {
        let mut data = Vec::new();
        for y in 0..SIZE {
            for x in 0..SIZE {
                let value = ((height(x, y) + 32768.0) * 256.0).round() as u32;
                data.extend([(value >> 16) as u8, (value >> 8) as u8, value as u8]);
            }
        }
        let mut png = Vec::new();
        let mut encoder = png::Encoder::new(&mut png, SIZE, SIZE);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&data).unwrap();
        writer.finish().unwrap();
        png
    }

    #[test]
    fn places_are_measured_on_the_sphere() {
        let coruna = Point {
            lat: 43.3623,
            lon: -8.4115,
        };
        let santiago = Point {
            lat: 42.8806,
            lon: -8.5449,
        };
        let d = coruna.distance_m(santiago);
        assert!((d - 54_600.0).abs() < 500.0, "{d}");
        let bearing = coruna.bearing(santiago);
        assert!((190.0..=193.0).contains(&bearing), "{bearing}");
        let middle = coruna.towards(santiago, 0.5);
        assert!((middle.distance_m(coruna) - d / 2.0).abs() < 1.0);
        assert_eq!(coruna.towards(santiago, 0.0), coruna);
        assert!(santiago.towards(santiago, 0.5).distance_m(santiago) < 1e-6);
    }

    #[test]
    fn a_place_falls_on_its_tile() {
        // A Coruña, at zoom 12: tile 1952 across, 1499 down.
        let (pixels, (fx, fy)) = corners(Point {
            lat: 43.3623,
            lon: -8.4115,
        });
        assert_eq!(
            tile_of(pixels[0].0, pixels[0].1),
            TileId { x: 1952, y: 1499 }
        );
        assert!((0.0..1.0).contains(&fx) && (0.0..1.0).contains(&fy));
        // Round the world at the date line, held at the top.
        let (pixels, _) = corners(Point {
            lat: 89.0,
            lon: 179.9999,
        });
        assert_eq!(pixels[1].0, 0);
        assert_eq!(pixels[0].1, 0);
    }

    #[test]
    fn a_tile_tells_its_heights() {
        let tile = decode(&png_of(|x, y| f64::from(x) - f64::from(y) / 2.0)).unwrap();
        assert_eq!(tile.0[0], 0.0);
        assert_eq!(tile.0[5], 5.0);
        assert_eq!(tile.0[(10 * SIZE + 4) as usize], -1.0);
        assert!(decode(b"not a png").is_err());
    }

    #[tokio::test]
    async fn heights_and_profiles_come_from_tiles_kept() {
        let dir = tempfile::tempdir().unwrap();
        let terrain = Terrain::new(dir.path().to_owned());
        // Every tile around A Coruña rising eastwards, a metre a pixel.
        for x in 1950..=1954 {
            for y in 1497..=1501 {
                let base = f64::from((x - 1950) * SIZE);
                let png = png_of(|px, _| base + f64::from(px));
                keep(&terrain.path(TileId { x, y }), &png).unwrap();
            }
        }
        let a = Point {
            lat: 43.3623,
            lon: -8.4115,
        };
        let b = Point {
            lat: 43.3623,
            lon: -8.3,
        };
        let heights = terrain.heights(&[a, b]).await.unwrap();
        let (ax, _) = a.pixel();
        let expected = ax - f64::from(1950 * SIZE);
        assert!(
            (heights[0] - expected).abs() < 1e-3,
            "{heights:?} {expected}"
        );
        assert!(heights[1] > heights[0]);
        let profile = terrain.profile(a, b, 100.0).await.unwrap();
        assert_eq!(profile.heights.len(), 92);
        assert!((profile.step_m * 91.0 - profile.distance_m).abs() < 1e-6);
        assert!(profile.heights.windows(2).all(|w| w[1] >= w[0]));
        assert!(terrain.bytes().await > 0);
        terrain.clear().await.unwrap();
        assert_eq!(terrain.bytes().await, 0);
    }
}
