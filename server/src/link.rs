// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! What lies between two antennas, and how much of a signal gets across:
//! the ground between them, read from the terrain, and the loss over it as
//! the Irregular Terrain Model has it.

use crate::terrain::{EARTH_RADIUS_M, Point, Terrain};
use anyhow::Result;
use longley_rice::{
    Climate, P2pParams, Polarization, PropagationMode, Variability, VariabilityMode, p2p_cr,
};
use meshctl_api::link::{EARTH_FACTOR, LinkAsk, LinkEnd, LinkMode, LinkProfile, LinkRadio};

/// How far apart the ground is read, in metres: about as fine as the
/// terrain's own pixels.
pub const STEP_M: f64 = 30.0;

/// The ground the model takes, when nothing better is known: average,
/// under a temperate climate, at the usual refractivity.
const CLIMATE: Climate = Climate::ContinentalTemperate;
const N_0: f64 = 301.0;
const EPSILON: f64 = 15.0;
const SIGMA: f64 = 0.005;

/// Why a link could not be worked out.
#[derive(Debug)]
pub enum LinkError {
    /// The ground's heights could not be had.
    Terrain(anyhow::Error),
    /// The model does not take it.
    Model(longley_rice::Error),
}

/// What lies between the two ends of a link, and what gets across.
pub async fn profile(terrain: &Terrain, ask: &LinkAsk) -> Result<LinkProfile, LinkError> {
    let from = point(&ask.from);
    let to = point(&ask.to);
    let ground = terrain
        .profile(from, to, STEP_M)
        .await
        .map_err(LinkError::Terrain)?;
    let loss = loss(
        &ground.heights,
        ground.step_m,
        &ask.from,
        &ask.to,
        &ask.radio,
    )
    .map_err(LinkError::Model)?;
    let last = ground.heights.len() - 1;
    let from_antenna_m = ground.heights[0] + ask.from.height_m;
    let to_antenna_m = ground.heights[last] + ask.to.height_m;
    let distance_m = ground.distance_m;
    let wavelength = ask.radio.wavelength_m();
    // The ground as a straight line between the antennas meets it, and
    // how much room the line leaves, in Fresnel zones.
    let mut clearance = f64::INFINITY;
    let mut clearance_at_m = distance_m / 2.0;
    let seen: Vec<f64> = ground
        .heights
        .iter()
        .enumerate()
        .map(|(i, height)| {
            let d1 = ground.step_m * i as f64;
            let d2 = (distance_m - d1).max(0.0);
            let raised = height + d1 * d2 / (2.0 * EARTH_FACTOR * EARTH_RADIUS_M);
            if i > 0 && i < last {
                let line = from_antenna_m + (to_antenna_m - from_antenna_m) * d1 / distance_m;
                let zone = (wavelength * d1 * d2 / distance_m).sqrt();
                let room = (line - raised) / zone;
                if room < clearance {
                    clearance = room;
                    clearance_at_m = d1;
                }
            }
            raised
        })
        .collect();
    let sensitivity_dbm = ask.radio.sensitivity_dbm();
    let received_dbm = ask.radio.tx_power_dbm + ask.from.gain_dbi + ask.to.gain_dbi - loss.loss_db;
    Ok(LinkProfile {
        distance_m,
        bearing: from.bearing(to),
        back_bearing: to.bearing(from),
        step_m: ground.step_m,
        ground: seen,
        from_antenna_m,
        to_antenna_m,
        // So near that no ground lies between: all clear.
        clearance: if clearance.is_finite() {
            clearance
        } else {
            1.0
        },
        clearance_at_m,
        free_space_db: loss.intermediate.a_fs_db,
        loss_db: loss.loss_db,
        mode: match loss.intermediate.mode {
            // The model takes a link as in sight up to where both horizons
            // meet, as they do on one ridge that each end sees: still, the
            // ground is in the way, and the signal bends over it.
            PropagationMode::LineOfSight if clearance < 0.0 => LinkMode::Diffraction,
            PropagationMode::LineOfSight => LinkMode::LineOfSight,
            PropagationMode::Diffraction => LinkMode::Diffraction,
            PropagationMode::Troposcatter => LinkMode::Troposcatter,
        },
        received_dbm,
        sensitivity_dbm,
    })
}

fn point(end: &LinkEnd) -> Point {
    Point {
        lat: end.latitude,
        lon: end.longitude,
    }
}

/// The median loss over the ground given, from one antenna to the other.
pub fn loss(
    heights: &[f64],
    step_m: f64,
    from: &LinkEnd,
    to: &LinkEnd,
    radio: &LinkRadio,
) -> Result<longley_rice::Loss, longley_rice::Error> {
    let params = P2pParams {
        tx_height_m: from.height_m,
        rx_height_m: to.height_m,
        profile: heights,
        resolution_m: step_m,
        climate: CLIMATE,
        n_0: N_0,
        frequency_mhz: radio.frequency_mhz,
        polarization: Polarization::Vertical,
        epsilon: EPSILON,
        sigma: SIGMA,
        variability: Variability::new(VariabilityMode::Mobile),
    };
    p2p_cr(&params, 50.0, 50.0)
}
