// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Starlight over the whole sky, at the resolution of the star map.
//!
//! The map holds one value per 0.46° pixel and neighbouring pixels can differ
//! tenfold. Interpolating a coarser grid would smear every star into a streak
//! that is not in the model, so starlight is looked up pixel by pixel instead.

use super::evaluate::{contribution, evaluate_all, resolve, Stop};
use crate::model::{library_time, Component, Pointing, Site};
use chrono::{DateTime, Utc};
use nsb::{HorizontalTarget, NsbEvaluator, StarlightExtinction, Target, DEG};

/// Square picture of the sky: zenith at the centre, horizon touching the edges,
/// North up and East left. Distance to the centre is proportional to the zenith
/// distance.
pub struct SkyRaster;

impl SkyRaster {
    /// A pixel spans 0.25°, about half a pixel of the bundled star map. Odd, so
    /// that the central pixel is the zenith itself.
    pub const SIZE: usize = 721;

    /// Altitude and azimuth of a pixel centre, `None` below the horizon.
    pub fn direction(row: usize, column: usize) -> Option<(f64, f64)> {
        let offset = |index: usize| 1.0 - (2 * index + 1) as f64 / Self::SIZE as f64;
        let (north, east) = (offset(row), offset(column));
        let distance = north.hypot(east);
        (distance <= 1.0).then(|| {
            let azimuth = east.atan2(north).to_degrees().rem_euclid(360.0);
            (90.0 * (1.0 - distance), azimuth)
        })
    }

    /// Row and column of the pixel that contains a direction above the horizon.
    pub fn pixel(alt: f64, az: f64) -> (usize, usize) {
        let distance = (90.0 - alt) / 90.0;
        let (east, north) = az.to_radians().sin_cos();
        let index = |offset: f64| {
            let position = (1.0 - offset * distance) / 2.0 * Self::SIZE as f64;
            (position.max(0.0) as usize).min(Self::SIZE - 1)
        };
        (index(north), index(east))
    }
}

/// Starlight radiance of every [`SkyRaster`] pixel, zero below the horizon.
#[derive(Debug)]
pub struct StarImage {
    radiance: Vec<f32>,
    step: usize,
}

impl StarImage {
    pub fn step(&self) -> usize {
        self.step
    }

    pub fn row(&self, row: usize) -> &[f32] {
        &self.radiance[row * SkyRaster::SIZE..][..SkyRaster::SIZE]
    }

    pub fn at(&self, alt: f64, az: f64) -> f64 {
        let (row, column) = SkyRaster::pixel(alt, az);
        f64::from(self.row(row)[column])
    }

    /// Look up one pixel in `step` along each axis and repeat it over the rest;
    /// a step of 1 is the full picture.
    pub fn compute(
        evaluator: &NsbEvaluator,
        site: &Site,
        time: DateTime<Utc>,
        step: usize,
        superseded: &(impl Fn() -> bool + Sync),
    ) -> Result<Self, Stop> {
        const SIZE: usize = SkyRaster::SIZE;
        let axes = HorizontalAxes::new(site, time)?;
        // Reading the map and applying the air apart spares the library from
        // working out the altitude of every pixel, which takes 20 times longer.
        let above = evaluator
            .config()
            .clone()
            .with_starlight_extinction(StarlightExtinction::None);
        let above = NsbEvaluator::with_config(above).map_err(|e| e.to_string())?;
        let air = evaluator
            .starlight_propagation(site.observer(), library_time(time))
            .map_err(|e| e.to_string())?;
        let look_up = |row: usize, column: usize| -> Result<f32, String> {
            let Some((alt, az)) = SkyRaster::direction(row, column) else {
                return Ok(0.0);
            };
            let target = axes.target(alt, az);
            let source = contribution(&above, Component::Starlight, site, time, target)?
                .ok_or_else(|| "Starlight is not defined over the whole sky".to_owned())?;
            let air = air
                .towards(HorizontalTarget::new(alt * DEG, az * DEG))
                .map_err(|e| e.to_string())?;
            Ok((air.direct.value() * source.radiance + air.scattered.value()) as f32)
        };
        let rows = evaluate_all(SIZE.div_ceil(step), superseded, |row| {
            (0..SIZE.div_ceil(step))
                .map(|column| look_up(row * step, column * step))
                .collect::<Result<Vec<f32>, String>>()
        })?;
        let radiance = (0..SIZE * SIZE)
            .map(|index| rows[index / SIZE / step][index % SIZE / step])
            .collect();
        Ok(Self { radiance, step })
    }
}

/// Equatorial directions of the local North, East and zenith.
///
/// At one instant the horizontal and equatorial frames differ by a rotation, so
/// three transformed axes replace one costly transformation per pixel.
pub(super) struct HorizontalAxes([[f64; 3]; 3]);

impl HorizontalAxes {
    pub(super) fn new(site: &Site, time: DateTime<Utc>) -> Result<Self, String> {
        let axis = |alt, az| -> Result<[f64; 3], String> {
            let target = resolve(Pointing::Horizontal { alt, az }.direction(), site, time)?;
            let (ra_sin, ra_cos) = target.ra().value().to_radians().sin_cos();
            let (dec_sin, dec_cos) = target.dec().value().to_radians().sin_cos();
            Ok([dec_cos * ra_cos, dec_cos * ra_sin, dec_sin])
        };
        Ok(Self([axis(0.0, 0.0)?, axis(0.0, 90.0)?, axis(90.0, 0.0)?]))
    }

    pub(super) fn target(&self, alt: f64, az: f64) -> Target {
        let (alt_sin, alt_cos) = alt.to_radians().sin_cos();
        let (az_sin, az_cos) = az.to_radians().sin_cos();
        let local = [alt_cos * az_cos, alt_cos * az_sin, alt_sin];
        let [x, y, z]: [f64; 3] =
            std::array::from_fn(|i| (0..3).map(|axis| local[axis] * self.0[axis][i]).sum());
        let ra = y.atan2(x).to_degrees().rem_euclid(360.0);
        let dec = z.atan2(x.hypot(y)).to_degrees();
        Target::new(ra * DEG, dec * DEG)
    }
}
