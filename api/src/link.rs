// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Óscar García Amor <ogarcia@connectical.com>

//! Radio links: what lies between two antennas, the ground and the air, and
//! how much of a radio's signal is likely to get across.

use serde::{Deserialize, Serialize};

/// The effective earth's radius over the real one, the usual 4/3: how the
/// air bends a signal back towards the ground.
pub const EARTH_FACTOR: f64 = 4.0 / 3.0;

/// The fraction of the first Fresnel zone to keep clear for a link to be
/// as good as in free space.
pub const FRESNEL_CLEAR: f64 = 0.6;

/// The receiver's noise figure taken for a LoRa radio, in dB.
pub const NOISE_FIGURE_DB: f64 = 6.0;

/// One end of a link.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LinkEnd {
    pub latitude: f64,
    pub longitude: f64,
    /// The antenna's height above the ground, in metres.
    #[cfg_attr(feature = "openapi", schema(example = 1.0))]
    pub height_m: f64,
    /// The antenna's gain, in dBi, with what its cable loses taken off.
    #[serde(default = "stock_gain")]
    #[cfg_attr(feature = "openapi", schema(example = 0.0))]
    pub gain_dbi: f64,
}

/// A stock antenna's gain, taken low: a whip as it comes with a board,
/// rarely tuned well, or one inside it, does worse than the 2 dBi said of it.
fn stock_gain() -> f64 {
    0.0
}

/// How the radios on a link send and hear.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LinkRadio {
    #[cfg_attr(feature = "openapi", schema(example = 869.525))]
    pub frequency_mhz: f64,
    /// What it sends with, in dBm.
    #[cfg_attr(feature = "openapi", schema(example = 22.0))]
    pub tx_power_dbm: f64,
    #[cfg_attr(feature = "openapi", schema(example = 11))]
    pub spreading_factor: u8,
    #[cfg_attr(feature = "openapi", schema(example = 250.0))]
    pub bandwidth_khz: f64,
}

impl LinkRadio {
    /// The weakest signal it hears, in dBm: the noise across its bandwidth
    /// and its receiver's, less how far under the noise its spreading
    /// factor still reads a packet.
    pub fn sensitivity_dbm(&self) -> f64 {
        self.noise_dbm() + self.snr_floor_db()
    }

    /// The lowest SNR it still reads a packet at, in dB, by its spreading
    /// factor: under the noise. A margin over its sensitivity is an SNR
    /// that much over this.
    pub fn snr_floor_db(&self) -> f64 {
        match self.spreading_factor {
            ..=5 => -2.5,
            6 => -5.0,
            7 => -7.5,
            8 => -10.0,
            9 => -12.5,
            10 => -15.0,
            11 => -17.5,
            _ => -20.0,
        }
    }

    /// The noise it hears across its bandwidth, its receiver's own too, in
    /// dBm: what a signal's SNR is over.
    pub fn noise_dbm(&self) -> f64 {
        -174.0 + 10.0 * (self.bandwidth_khz * 1000.0).log10() + NOISE_FIGURE_DB
    }

    /// The length of its wave, in metres.
    pub fn wavelength_m(&self) -> f64 {
        299_792_458.0 / (self.frequency_mhz * 1e6)
    }
}

/// A link asked about: from one end to the other, sent with a radio.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LinkAsk {
    pub from: LinkEnd,
    pub to: LinkEnd,
    pub radio: LinkRadio,
}

/// What lies between the two ends of a link, and what is likely to get
/// across.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LinkProfile {
    /// Along the earth's surface, in metres.
    pub distance_m: f64,
    /// Which way the far end lies from the near one, in degrees from north.
    pub bearing: f64,
    /// And the near end from the far one.
    pub back_bearing: f64,
    /// How far apart the points of `ground` are, in metres.
    pub step_m: f64,
    /// The ground at equal steps from one end to the other, both included,
    /// in metres above sea level, raised by the earth's bulge between the
    /// ends: as a straight line between the antennas meets it.
    pub ground: Vec<f64>,
    /// How high each antenna is above sea level, in metres.
    pub from_antenna_m: f64,
    pub to_antenna_m: f64,
    /// The least room between the line and the ground on the way, in first
    /// Fresnel zones: below 0 the ground blocks the line, from
    /// [`FRESNEL_CLEAR`] on it is as clear as free space.
    pub clearance: f64,
    /// Where that is, from the near end, in metres.
    pub clearance_at_m: f64,
    /// The loss in free space, in dB.
    pub free_space_db: f64,
    /// The loss over this ground, in dB: the median the Irregular Terrain
    /// Model gives.
    pub loss_db: f64,
    /// How the signal mostly gets across, as the model has it.
    pub mode: LinkMode,
    /// What reaches the far end, in dBm.
    pub received_dbm: f64,
    /// The weakest signal the radio hears, in dBm.
    pub sensitivity_dbm: f64,
}

impl LinkProfile {
    /// How much stronger than the weakest heard it arrives, in dB: below 0,
    /// it is not likely to be.
    pub fn margin_db(&self) -> f64 {
        self.received_dbm - self.sensitivity_dbm
    }
}

/// How a signal mostly gets across.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum LinkMode {
    /// Straight, in sight.
    LineOfSight,
    /// Bent over what is in the way.
    Diffraction,
    /// Scattered by the air, far beyond the horizon.
    Troposcatter,
}

/// The nearest and the farthest a coverage is worked out to, in metres.
pub const COVERAGE_LEAST_M: f64 = 500.0;
pub const COVERAGE_MOST_M: f64 = 100_000.0;

/// What a radio's links and coverages are worked out with, each only where
/// it was changed: else, its antennas as usual, and how it sends as its
/// settings say. A is a coverage's antenna, B the one it is heard with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(default)]
pub struct LinkParams {
    /// Each antenna's height above the ground, in metres, up to
    /// [`HEIGHT_MOST_M`].
    pub height_a_m: Option<f64>,
    pub height_b_m: Option<f64>,
    /// And its gain, in dBi, within [`GAIN_DBI`].
    pub gain_a_dbi: Option<f64>,
    pub gain_b_dbi: Option<f64>,
    /// How the radio sends.
    pub frequency_mhz: Option<f64>,
    pub tx_power_dbm: Option<f64>,
    /// From 5 to 12.
    pub spreading_factor: Option<u8>,
    pub bandwidth_khz: Option<f64>,
    /// How far around a coverage goes, in metres, as in [`CoverageAsk`].
    pub radius_m: Option<f64>,
}

/// The highest an antenna is taken, in metres, and the gains taken, in dBi.
pub const HEIGHT_MOST_M: f64 = 3_000.0;
pub const GAIN_DBI: std::ops::RangeInclusive<f64> = -30.0..=40.0;

// As a radio's, which is told apart and hashed: by their bits, every one
// kept finite.
impl Eq for LinkParams {}

impl std::hash::Hash for LinkParams {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        for v in [
            self.height_a_m,
            self.height_b_m,
            self.gain_a_dbi,
            self.gain_b_dbi,
            self.frequency_mhz,
            self.tx_power_dbm,
            self.bandwidth_khz,
            self.radius_m,
        ] {
            v.map(f64::to_bits).hash(state);
        }
        self.spreading_factor.hash(state);
    }
}

impl LinkParams {
    /// Whether every one given is one a link can be worked out with.
    #[must_use]
    pub fn sound(&self) -> bool {
        let within = |v: Option<f64>, range: std::ops::RangeInclusive<f64>| {
            v.is_none_or(|v| v.is_finite() && range.contains(&v))
        };
        within(self.height_a_m, 0.0..=HEIGHT_MOST_M)
            && within(self.height_b_m, 0.0..=HEIGHT_MOST_M)
            && within(self.gain_a_dbi, GAIN_DBI)
            && within(self.gain_b_dbi, GAIN_DBI)
            && within(self.frequency_mhz, 20.0..=20_000.0)
            && within(self.tx_power_dbm, -30.0..=60.0)
            && self
                .spreading_factor
                .is_none_or(|sf| (5..=12).contains(&sf))
            && within(self.bandwidth_khz, 1.0..=2_000.0)
            && within(self.radius_m, COVERAGE_LEAST_M..=COVERAGE_MOST_M)
    }
}

/// From how many dB over the weakest heard a link is taken as good, and
/// from how many as with room to spare: how coverage is coloured.
pub const MARGIN_GOOD_DB: f64 = 10.0;
pub const MARGIN_ROOMY_DB: f64 = 20.0;

/// A coverage asked for: where its antenna is, how far around, the
/// antennas it is heard with, and the radio.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CoverageAsk {
    /// What it is called in the list of coverages.
    #[cfg_attr(feature = "openapi", schema(example = "Monte de San Pedro"))]
    pub name: String,
    /// The node it is of, if any.
    #[serde(default)]
    pub node: Option<u32>,
    pub site: LinkEnd,
    /// How far around, in metres, from [`COVERAGE_LEAST_M`] up to
    /// [`COVERAGE_MOST_M`]. None, as far as it is likely heard: found first
    /// along a few radials out to the most, and given in the coverage kept.
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(example = 15000.0))]
    pub radius_m: Option<f64>,
    /// The antenna it is heard with everywhere: its height above the
    /// ground, in metres, and its gain, in dBi.
    #[serde(default = "stock_height")]
    #[cfg_attr(feature = "openapi", schema(example = 1.0))]
    pub receiver_height_m: f64,
    #[serde(default = "stock_gain")]
    #[cfg_attr(feature = "openapi", schema(example = 0.0))]
    pub receiver_gain_dbi: f64,
    pub radio: LinkRadio,
}

/// A hand-held antenna's height.
fn stock_height() -> f64 {
    1.0
}

/// A coverage worked out and kept: what was asked, where its image lies on
/// the map, and whether it is shown.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Coverage {
    pub id: i64,
    pub ask: CoverageAsk,
    /// The image's edges, in degrees: it is drawn in the map's own
    /// projection, Web Mercator, between them.
    pub south: f64,
    pub west: f64,
    pub north: f64,
    pub east: f64,
    pub shown: bool,
    /// When it was worked out, in seconds since the epoch.
    pub created_at: i64,
}

/// A change to a kept coverage: its name, or whether it is shown.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CoverageChange {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub shown: Option<bool>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_radio_hears_as_low_as_its_spreading_factor_lets() {
        let radio = |spreading_factor, bandwidth_khz| LinkRadio {
            frequency_mhz: 869.525,
            tx_power_dbm: 22.0,
            spreading_factor,
            bandwidth_khz,
        };
        // As the datasheets have it, within a dB or so.
        assert!((radio(7, 125.0).sensitivity_dbm() + 124.5).abs() < 0.05);
        assert!((radio(12, 125.0).sensitivity_dbm() + 137.0).abs() < 0.05);
        assert!((radio(11, 250.0).sensitivity_dbm() + 131.5).abs() < 0.1);
        assert!((radio(7, 125.0).wavelength_m() - 0.3448).abs() < 1e-3);
    }
}
