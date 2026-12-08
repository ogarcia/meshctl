// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! Where a radio is likely heard around an antenna: the ground read along
//! radials out from it, the Irregular Terrain Model's loss to every few
//! steps of each, and an image of the margin over what the radio hears,
//! drawn in the map's own projection to lie over it.

use crate::link::{LinkError, STEP_M};
use crate::store::CoverageEdges;
use crate::terrain::{Point, Terrain};
use meshctl_api::link::{
    COVERAGE_LEAST_M, COVERAGE_MOST_M, CoverageAsk, LinkEnd, MARGIN_GOOD_DB, MARGIN_ROOMY_DB,
};
use std::f64::consts::{FRAC_PI_4, PI};

/// How far apart, at most, the radials are at their far ends, in metres.
const RADIAL_GAP_M: f64 = 150.0;

/// How many radials, at least and at most.
const RADIALS_LEAST: usize = 360;
const RADIALS_MOST: usize = 1440;

/// Every how many of the ground's steps a receiver is taken along a radial.
const RECEIVER_EVERY: usize = 2;

/// How many radials have their ground read at once.
const RADIALS_AT_ONCE: usize = 64;

/// How many metres an image's pixel is, about, and how many pixels a side
/// has, at least and at most.
const PIXEL_M: f64 = 40.0;
const SIDE_LEAST: u32 = 256;
const SIDE_MOST: u32 = 1024;

/// The colours drawn, in RGBA: the map's own for a fair route and a good
/// one, and a deeper green for room to spare; see through, the map under.
const FAIR: [u8; 4] = [0xf0, 0x8c, 0x00, 115];
const GOOD: [u8; 4] = [0x0c, 0xa6, 0x78, 105];
const ROOMY: [u8; 4] = [0x08, 0x7f, 0x5b, 150];

/// How far is looked, without a radius asked, for where the coverage ends:
/// along how many radials, the ground read every how many metres of each,
/// a receiver every how many of those steps; and how much further than the
/// farthest heard it goes, for what lies between the radials.
const REACH_RADIALS: usize = 72;
const REACH_STEP_M: f64 = 100.0;
const REACH_RECEIVER_EVERY: usize = 5;
const REACH_MORE: f64 = 1.1;

/// A coverage worked out: how far around it goes, where its image lies, and
/// the image, as PNG.
pub struct Worked {
    pub radius_m: f64,
    pub edges: CoverageEdges,
    pub png: Vec<u8>,
}

/// Works a coverage out: how far it goes, if not asked, then the ground,
/// read as needed, and the loss to each receiver, on every core.
pub async fn work_out(terrain: &Terrain, ask: &CoverageAsk) -> Result<Worked, LinkError> {
    let site = Point {
        lat: ask.site.latitude,
        lon: ask.site.longitude,
    };
    let radius = match ask.radius_m {
        Some(radius) => radius,
        None => reach(terrain, site, ask).await?,
    };
    let steps = ((radius / STEP_M).ceil() as usize).max(RECEIVER_EVERY);
    let step_m = radius / steps as f64;
    let radials =
        ((2.0 * PI * radius / RADIAL_GAP_M).ceil() as usize).clamp(RADIALS_LEAST, RADIALS_MOST);
    let mut grounds: Vec<Vec<f64>> = Vec::with_capacity(radials);
    for first in (0..radials).step_by(RADIALS_AT_ONCE) {
        let these = first..(first + RADIALS_AT_ONCE).min(radials);
        let points: Vec<Point> = these
            .clone()
            .flat_map(|r| {
                let bearing = r as f64 * 360.0 / radials as f64;
                (0..=steps).map(move |i| site.going(bearing, i as f64 * step_m))
            })
            .collect();
        let heights = terrain.heights(&points).await.map_err(LinkError::Terrain)?;
        grounds.extend(heights.chunks(steps + 1).map(<[f64]>::to_vec));
    }
    let ask = ask.clone();
    tokio::task::spawn_blocking(move || {
        let margins = margins(&grounds, step_m, RECEIVER_EVERY, &ask)?;
        Ok(draw(site, radius, step_m * RECEIVER_EVERY as f64, &margins))
    })
    .await
    .map_err(|err| LinkError::Terrain(err.into()))?
}

/// How far around a coverage is worth working out: as far as the radio is
/// heard along a few radials, out to the most, coarsely, and a little
/// more; within the least and the most a coverage goes.
async fn reach(terrain: &Terrain, site: Point, ask: &CoverageAsk) -> Result<f64, LinkError> {
    let steps = (COVERAGE_MOST_M / REACH_STEP_M).ceil() as usize;
    let step_m = COVERAGE_MOST_M / steps as f64;
    let points: Vec<Point> = (0..REACH_RADIALS)
        .flat_map(|r| {
            let bearing = r as f64 * 360.0 / REACH_RADIALS as f64;
            (0..=steps).map(move |i| site.going(bearing, i as f64 * step_m))
        })
        .collect();
    let heights = terrain.heights(&points).await.map_err(LinkError::Terrain)?;
    let grounds: Vec<Vec<f64>> = heights.chunks(steps + 1).map(<[f64]>::to_vec).collect();
    let ask = ask.clone();
    let farthest = tokio::task::spawn_blocking(move || {
        let margins = margins(&grounds, step_m, REACH_RECEIVER_EVERY, &ask)?;
        Ok::<_, LinkError>(farthest_heard(
            &margins,
            step_m * REACH_RECEIVER_EVERY as f64,
        ))
    })
    .await
    .map_err(|err| LinkError::Terrain(err.into()))??;
    Ok((farthest * REACH_MORE).clamp(COVERAGE_LEAST_M, COVERAGE_MOST_M))
}

/// How far out the farthest receiver heard is, along any radial, its
/// receivers so many metres apart.
fn farthest_heard(margins: &[Vec<f32>], apart_m: f64) -> f64 {
    margins
        .iter()
        .filter_map(|radial| radial.iter().rposition(|&m| m >= 0.0))
        .max()
        .map_or(0.0, |i| i as f64 * apart_m)
}

/// The margin over what the radio hears at each receiver of each radial,
/// one every so many of its steps, from the site out: the first, at the
/// site, as the next.
fn margins(
    grounds: &[Vec<f64>],
    step_m: f64,
    every: usize,
    ask: &CoverageAsk,
) -> Result<Vec<Vec<f32>>, LinkError> {
    let receiver = LinkEnd {
        height_m: ask.receiver_height_m,
        gain_dbi: ask.receiver_gain_dbi,
        ..ask.site
    };
    let sent = ask.radio.tx_power_dbm + ask.site.gain_dbi + ask.receiver_gain_dbi
        - ask.radio.sensitivity_dbm();
    let along = |ground: &Vec<f64>| -> Result<Vec<f32>, LinkError> {
        let mut out = vec![0.0_f32];
        for end in (every..ground.len()).step_by(every) {
            let loss = crate::link::loss(&ground[..=end], step_m, &ask.site, &receiver, &ask.radio)
                .map_err(LinkError::Model)?;
            out.push((sent - loss.loss_db) as f32);
        }
        out[0] = out.get(1).copied().unwrap_or(f32::NAN);
        Ok(out)
    };
    let threads = std::thread::available_parallelism().map_or(4, usize::from);
    let share = grounds.len().div_ceil(threads);
    std::thread::scope(|scope| {
        let working: Vec<_> = grounds
            .chunks(share)
            .map(|chunk| {
                scope.spawn(move || chunk.iter().map(along).collect::<Result<Vec<_>, _>>())
            })
            .collect();
        let mut all = Vec::with_capacity(grounds.len());
        for work in working {
            all.extend(work.join().expect("a coverage's radials stopped")?);
        }
        Ok(all)
    })
}

/// Web Mercator's height for a latitude, in radians.
fn mercator(lat: f64) -> f64 {
    (FRAC_PI_4 + lat.to_radians() / 2.0).tan().ln()
}

/// And the latitude for a height.
fn latitude(y: f64) -> f64 {
    (2.0 * y.exp().atan() - PI / 2.0).to_degrees()
}

/// The colour of a margin: none where it is not heard.
fn colour(margin: f64) -> [u8; 4] {
    if !margin.is_finite() || margin < 0.0 {
        [0; 4]
    } else if margin < MARGIN_GOOD_DB {
        FAIR
    } else if margin < MARGIN_ROOMY_DB {
        GOOD
    } else {
        ROOMY
    }
}

/// The image of the margins, in Web Mercator between its edges: each
/// pixel's between the two nearest radials and the two nearest receivers.
fn draw(site: Point, radius: f64, apart_m: f64, margins: &[Vec<f32>]) -> Worked {
    let north = site.going(0.0, radius).lat;
    let south = site.going(180.0, radius).lat;
    let east = site.going(90.0, radius).lon;
    let west = site.going(270.0, radius).lon;
    let width = ((2.0 * radius / PIXEL_M) as u32).clamp(SIDE_LEAST, SIDE_MOST);
    let (top, bottom) = (mercator(north), mercator(south));
    let across = (east - west).to_radians();
    let height = ((f64::from(width) * (top - bottom) / across).round() as u32).max(1);
    let radials = margins.len();
    let at = |radial: usize, receiver: usize| -> Option<f64> {
        let value = *margins[radial % radials].get(receiver)?;
        value.is_finite().then_some(f64::from(value))
    };
    let mut pixels = vec![0_u8; (width * height * 4) as usize];
    for row in 0..height {
        let y = top - (f64::from(row) + 0.5) / f64::from(height) * (top - bottom);
        let lat = latitude(y);
        for column in 0..width {
            let lon = west + (f64::from(column) + 0.5) / f64::from(width) * (east - west);
            let here = Point { lat, lon };
            let distance = site.distance_m(here);
            if distance > radius {
                continue;
            }
            let way = site.bearing(here) / 360.0 * radials as f64;
            let (r0, t) = (way.floor() as usize, way.fract());
            let out = distance / apart_m;
            let (j0, u) = (out.floor() as usize, out.fract());
            // Each corner weighed, those with no margin left out.
            let mut sum = 0.0;
            let mut weight = 0.0;
            for (radial, receiver, w) in [
                (r0, j0, (1.0 - t) * (1.0 - u)),
                (r0 + 1, j0, t * (1.0 - u)),
                (r0, j0 + 1, (1.0 - t) * u),
                (r0 + 1, j0 + 1, t * u),
            ] {
                if let Some(value) = at(radial, receiver) {
                    sum += value * w;
                    weight += w;
                }
            }
            let margin = if weight > 0.0 { sum / weight } else { f64::NAN };
            let index = ((row * width + column) * 4) as usize;
            pixels[index..index + 4].copy_from_slice(&colour(margin));
        }
    }
    Worked {
        radius_m: radius,
        edges: [south, west, north, east],
        png: png_of(width, height, &pixels),
    }
}

/// Pixels in RGBA as a PNG.
fn png_of(width: u32, height: u32, pixels: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    // Into memory: it cannot fail but for a wrong size, and it is right.
    let mut writer = encoder.write_header().expect("a coverage's image");
    writer.write_image_data(pixels).expect("a coverage's image");
    drop(writer);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mercator_goes_there_and_back() {
        for lat in [-60.0, -10.5, 0.0, 43.36, 70.0] {
            assert!((latitude(mercator(lat)) - lat).abs() < 1e-9);
        }
    }

    #[test]
    fn a_place_some_way_off_is_that_far() {
        let site = Point {
            lat: 43.36,
            lon: -8.41,
        };
        for bearing in [0.0, 45.0, 90.0, 200.0, 359.0] {
            let there = site.going(bearing, 12_000.0);
            assert!((site.distance_m(there) - 12_000.0).abs() < 0.5);
            let back = site.bearing(there);
            assert!((back - bearing).abs() < 0.01 || (back - bearing).abs() > 359.99);
        }
    }

    #[test]
    fn margins_are_coloured_by_how_much_room_they_leave() {
        assert_eq!(colour(-1.0), [0; 4]);
        assert_eq!(colour(f64::NAN), [0; 4]);
        assert_eq!(colour(3.0), FAIR);
        assert_eq!(colour(12.0), GOOD);
        assert_eq!(colour(25.0), ROOMY);
    }

    #[test]
    fn an_image_covers_the_circle_and_nothing_beyond() {
        let site = Point {
            lat: 43.36,
            lon: -8.41,
        };
        // Good everywhere: every pixel inside coloured, the corners not.
        let margins = vec![vec![15.0_f32; 60]; 360];
        let worked = draw(site, 5_000.0, 100.0, &margins);
        let [south, west, north, east] = worked.edges;
        assert!(south < 43.36 && 43.36 < north && west < -8.41 && -8.41 < east);
        let decoder = png::Decoder::new(std::io::Cursor::new(worked.png));
        let mut reader = decoder.read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut pixels).unwrap();
        let pixel = |x: u32, y: u32| {
            let i = ((y * info.width + x) * 4) as usize;
            [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
        };
        assert_eq!(pixel(info.width / 2, info.height / 2), GOOD);
        assert_eq!(pixel(0, 0), [0; 4]);
        assert_eq!(pixel(info.width - 1, info.height - 1), [0; 4]);
        // Round on the map: about as tall as wide.
        assert!((f64::from(info.height) / f64::from(info.width) - 1.0).abs() < 0.02);
    }
}
