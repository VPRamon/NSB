// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Smooth sky radiance over the field of view.
//!
//! Zodiacal light, airglow and moonlight change slowly over a few degrees, so
//! the sky is evaluated on a coarse grid of the tangent plane and interpolated
//! for each ray. A camera with thousands of pixels then needs tens of
//! evaluations.
//!
//! Starlight changes from one map pixel to the next. Only the effect of the air
//! on it is smooth, so that is interpolated and the map is read at every ray.

use crate::{invalid, optics::Ray, Result};
use nsb::units::area::SquareCentimeter;
use rayon::prelude::*;
use std::collections::BTreeMap;

/// Named components with their band radiance `[incident, detected]`.
pub(crate) type Radiances = Vec<(&'static str, [f64; 2])>;

/// Factors that turn a star map value into band radiance `[incident, detected]`:
/// `direct · map + scattered`.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct StarAir {
    pub(crate) direct: [f64; 2],
    pub(crate) scattered: [f64; 2],
}

const MAX_NODES: usize = 20_000;

/// Rays of every pixel and the grid of sky directions that they need.
pub(crate) struct Field {
    pixels: Vec<Vec<Ray>>,
    grid: Grid,
    /// Grid nodes that touch a ray, with their place in [`Self::directions`].
    nodes: BTreeMap<[usize; 2], usize>,
}

impl Field {
    /// `spacing` is the largest distance between directions, in radians.
    pub(crate) fn new(pixels: Vec<Vec<Ray>>, spacing: f64) -> Result<Self> {
        let grid = Grid::covering(pixels.iter().flatten(), spacing)?;
        let mut nodes: BTreeMap<_, _> = pixels
            .iter()
            .flatten()
            .flat_map(|ray| grid.corners(ray.direction))
            .map(|(node, _)| (node, 0))
            .collect();
        nodes
            .values_mut()
            .zip(0..)
            .for_each(|(place, i)| *place = i);
        Ok(Self {
            pixels,
            grid,
            nodes,
        })
    }

    /// Tangent-plane directions where the sky must be known.
    pub(crate) fn directions(&self) -> Vec<[f64; 2]> {
        self.nodes.keys().map(|&n| self.grid.position(n)).collect()
    }

    /// Integrate the sky over each pixel, given one value per direction.
    ///
    /// The result is radiance × cm² × sr.
    pub(crate) fn integrate(&self, sky: &[Radiances]) -> Vec<Radiances> {
        let pixel = |rays: &Vec<Ray>| {
            let mut signal: Radiances = sky[0].iter().map(|(name, _)| (*name, [0.0; 2])).collect();
            for ray in rays {
                let etendue = etendue(ray);
                for (node, share) in self.grid.corners(ray.direction) {
                    let radiances = &sky[self.nodes[&node]];
                    for ((_, total), (_, radiance)) in signal.iter_mut().zip(radiances) {
                        for (total, radiance) in total.iter_mut().zip(radiance) {
                            *total += share * etendue * radiance;
                        }
                    }
                }
            }
            signal
        };
        self.pixels.iter().map(pixel).collect()
    }

    /// Integrate starlight over each pixel, given the air per direction and the
    /// star map as a function of the tangent-plane direction.
    pub(crate) fn integrate_stars(
        &self,
        air: &[StarAir],
        map: impl Fn([f64; 2]) -> Result<f64> + Sync,
    ) -> Result<Vec<[f64; 2]>> {
        let pixel = |rays: &Vec<Ray>| {
            let mut signal = [0.0; 2];
            for ray in rays {
                let stars = map(ray.direction)?;
                for (node, share) in self.grid.corners(ray.direction) {
                    let air = &air[self.nodes[&node]];
                    for (i, total) in signal.iter_mut().enumerate() {
                        let radiance = air.direct[i] * stars + air.scattered[i];
                        *total += share * etendue(ray) * radiance;
                    }
                }
            }
            Ok(signal)
        };
        self.pixels.par_iter().map(pixel).collect()
    }
}

/// Area × solid angle, in cm² sr.
fn etendue(ray: &Ray) -> f64 {
    ray.area.to::<SquareCentimeter>().value() * ray.solid_angle.value()
}

struct Grid {
    origin: [f64; 2],
    step: [f64; 2],
    cells: [usize; 2],
}

impl Grid {
    fn covering<'a>(rays: impl Iterator<Item = &'a Ray>, spacing: f64) -> Result<Self> {
        let mut low = [f64::INFINITY; 2];
        let mut high = [f64::NEG_INFINITY; 2];
        for ray in rays {
            let (area, solid_angle) = (ray.area.value(), ray.solid_angle.value());
            let numbers = [ray.direction[0], ray.direction[1], area, solid_angle];
            if !numbers.iter().all(|v| v.is_finite()) || area < 0.0 || solid_angle < 0.0 {
                return invalid("the optics returned a ray that is negative or not finite");
            }
            for axis in 0..2 {
                low[axis] = low[axis].min(ray.direction[axis]);
                high[axis] = high[axis].max(ray.direction[axis]);
            }
        }
        if low[0] > high[0] {
            return invalid("the optics returned no rays");
        }
        let cells = [0, 1].map(|axis| ((high[axis] - low[axis]) / spacing).ceil().max(1.0));
        if (cells[0] + 1.0) * (cells[1] + 1.0) > MAX_NODES as f64 {
            return invalid("the grid spacing is too fine for this field of view");
        }
        Ok(Self {
            origin: low,
            step: [0, 1].map(|axis| (high[axis] - low[axis]) / cells[axis]),
            cells: cells.map(|count| count as usize),
        })
    }

    fn position(&self, node: [usize; 2]) -> [f64; 2] {
        [0, 1].map(|axis| self.origin[axis] + self.step[axis] * node[axis] as f64)
    }

    /// Nodes around a direction and the bilinear share of each, without zeros.
    fn corners(&self, direction: [f64; 2]) -> impl Iterator<Item = ([usize; 2], f64)> {
        let place = [0, 1].map(|axis| {
            if self.step[axis] == 0.0 {
                return (0, 0.0);
            }
            let position = (direction[axis] - self.origin[axis]) / self.step[axis];
            let cell = (position.max(0.0) as usize).min(self.cells[axis] - 1);
            (cell, position - cell as f64)
        });
        let [(column, u), (row, v)] = place;
        [
            ([column, row], (1.0 - u) * (1.0 - v)),
            ([column + 1, row], u * (1.0 - v)),
            ([column, row + 1], (1.0 - u) * v),
            ([column + 1, row + 1], u * v),
        ]
        .into_iter()
        .filter(|(_, share)| *share != 0.0)
    }
}

/// Altitude and azimuth, in radians, of a tangent-plane direction.
pub(crate) fn horizontal(pointing: [f64; 2], [x, y]: [f64; 2]) -> [f64; 2] {
    let (alt_sin, alt_cos) = pointing[0].sin_cos();
    // Components towards the pointing azimuth, along it, and up.
    let forward = alt_cos - y * alt_sin;
    let up = alt_sin + y * alt_cos;
    [
        up.atan2(forward.hypot(x)),
        (pointing[1] + x.atan2(forward)).rem_euclid(std::f64::consts::TAU),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Camera, IdealOptics, Optics};
    use nsb::units::{area::SquareMeters, length::Meters};

    fn rays(camera: &Camera, area: f64) -> Vec<Vec<Ray>> {
        let optics = IdealOptics::new(SquareMeters::new(area)).unwrap();
        let of = |pixel| optics.rays(camera, pixel).unwrap();
        camera.pixels().iter().map(of).collect()
    }

    /// One component, `[incident, detected]` for each pixel.
    fn integrate(
        pixels: &[Vec<Ray>],
        spacing: f64,
        sky: impl Fn([f64; 2]) -> [f64; 2],
    ) -> Result<Vec<[f64; 2]>> {
        let field = Field::new(pixels.to_vec(), spacing)?;
        let values: Vec<_> = field
            .directions()
            .into_iter()
            .map(|d| vec![("sky", sky(d))])
            .collect();
        Ok(field
            .integrate(&values)
            .iter()
            .map(|signal| signal[0].1)
            .collect())
    }

    fn close(actual: f64, expected: f64, tolerance: f64) {
        assert!(
            (actual / expected - 1.0).abs() < tolerance,
            "{actual} {expected}"
        );
    }

    #[test]
    fn a_uniform_sky_gives_radiance_times_area_times_solid_angle() {
        let camera = Camera::square(Meters::new(10.0), 1, Meters::new(0.1)).unwrap();
        let signal = integrate(&rays(&camera, 2.0), 0.01, |_| [3.0, 0.6]).unwrap();
        let t2 = 0.005_f64.powi(2);
        let etendue = 2.0e4 * 4.0 * (t2 / (1.0 + t2)).asin();
        close(signal[0][0], 3.0 * etendue, 1e-9);
        close(signal[0][1], 0.6 * etendue, 1e-9);
    }

    #[test]
    fn a_linear_sky_is_interpolated_exactly_with_few_evaluations() {
        let camera = Camera::hexagonal(Meters::new(28.0), 10, Meters::new(0.05)).unwrap();
        let sky = |[x, y]: [f64; 2]| 1.0 + 4.0 * x - 7.0 * y;
        let pixels = rays(&camera, 1.0);
        let calls = Field::new(pixels.clone(), 0.01).unwrap().directions().len();
        let signal = integrate(&pixels, 0.01, |direction| [sky(direction), 0.0]).unwrap();
        assert!(calls < pixels.len() / 5, "{calls}");
        for (signal, rays) in signal.iter().zip(&pixels) {
            let weight = |ray: &Ray| 1e4 * ray.area.value() * ray.solid_angle.value();
            let exact: f64 = rays.iter().map(|r| weight(r) * sky(r.direction)).sum();
            close(signal[0], exact, 1e-12);
        }
    }

    #[test]
    fn interpolation_error_falls_with_the_square_of_the_spacing() {
        let camera = Camera::square(Meters::new(10.0), 9, Meters::new(0.1)).unwrap();
        let pixels = rays(&camera, 1.0);
        let total = |spacing: f64| -> f64 {
            integrate(&pixels, spacing, |[x, y]| [(20.0 * (x + y)).exp(), 0.0])
                .unwrap()
                .iter()
                .map(|signal| signal[0])
                .sum()
        };
        let reference = total(0.001);
        let errors = [0.02, 0.01].map(|spacing| (total(spacing) - reference).abs());
        let ratio = errors[0] / errors[1];
        assert!((3.0..5.5).contains(&ratio), "{errors:?}");
    }

    #[test]
    fn tangent_directions_follow_azimuth_and_altitude() {
        let degrees = |v: [f64; 2]| v.map(f64::to_degrees);
        let pointing = [60.0_f64, 350.0].map(f64::to_radians);
        let step = 2.0_f64.to_radians().tan();
        let near = |actual: [f64; 2], expected: [f64; 2]| {
            assert!((actual[0] - expected[0]).abs() < 1e-9, "{actual:?}");
            assert!((actual[1] - expected[1]).abs() < 1e-9, "{actual:?}");
        };
        near(degrees(horizontal(pointing, [0.0, 0.0])), [60.0, 350.0]);
        near(degrees(horizontal(pointing, [0.0, step])), [62.0, 350.0]);
        near(degrees(horizontal(pointing, [0.0, -step])), [58.0, 350.0]);
        // Sideways, along the great circle at right angles to the vertical.
        let [alt, az] = degrees(horizontal(pointing, [step, 0.0]));
        let two = 2.0_f64.to_radians();
        let expected_alt = (60.0_f64.to_radians().sin() * two.cos())
            .asin()
            .to_degrees();
        let expected_az = 350.0 + (step / 60.0_f64.to_radians().cos()).atan().to_degrees();
        near([alt, az], [expected_alt, expected_az]);
        // Past the zenith the azimuth is the opposite one.
        let top = [89.0_f64, 10.0].map(f64::to_radians);
        near(degrees(horizontal(top, [0.0, step])), [89.0, 190.0]);
    }

    #[test]
    fn broken_optics_and_excessive_grids_are_rejected() {
        let camera = Camera::square(Meters::new(10.0), 1, Meters::new(1.0)).unwrap();
        let good = rays(&camera, 1.0);
        let sky = |_| [1.0, 1.0];
        assert!(integrate(&good, 1e-6, sky).is_err());
        assert!(integrate(&[vec![]], 0.01, sky).is_err());
        let mut bad = good.clone();
        bad[0][0].area = SquareMeters::new(-1.0);
        assert!(integrate(&bad, 0.01, sky).is_err());
        bad[0][0].area = SquareMeters::new(f64::NAN);
        assert!(integrate(&bad, 0.01, sky).is_err());
    }
}
