// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! A whole star map as the source of the light that air scatters into one line of sight.

use super::harmonics::{Harmonics, Tilt};
use super::map::StarlightMap;
use super::output::StarlightOutputs;
use crate::evaluator::{Observer, Orientation};
use siderust::coordinates::cartesian::Direction;
use siderust::coordinates::frames::{Galactic, ICRS};
use siderust::coordinates::transform::TransformFrame;
use siderust::healpix::HealpixIndex;
use siderust::qtty::{Radian, Radians};
use std::f64::consts::{FRAC_PI_2, PI};
use std::sync::OnceLock;

/// Smooth brightness of a map and its errors, in ICRS axes or in those of a [`Horizon`].
#[derive(Debug, Clone)]
pub(super) struct WholeSky {
    pub(super) mean: StarlightOutputs,
    /// One sky for each of [`StarlightOutputs::linear_parts`].
    pub(super) parts: [Harmonics; 5],
}

impl WholeSky {
    fn new(map: &StarlightMap) -> Self {
        let grid = map.grid();
        let area = grid.pixel_area_sr();
        let samples = (0..grid.npix()).zip(map.pixels()).map(|(index, pixel)| {
            let centre: Direction<Galactic> = grid
                .pixel_center(HealpixIndex::new(index))
                .expect("the index is below the number of pixels");
            let values = pixel.output().linear_parts().map(|value| value * area);
            (centre.as_array(), values)
        });
        Self {
            mean: map.mean(),
            parts: Harmonics::of(samples).map(galactic_to_icrs),
        }
    }

    pub(super) fn turned_to(&self, horizon: &Horizon) -> Self {
        Self {
            mean: self.mean,
            parts: self.parts.each_ref().map(|part| horizon.turn(part)),
        }
    }
}

/// The [`WholeSky`] of a map, built when first needed. It follows from the map, so it does
/// not count when two maps are compared.
#[derive(Debug, Clone, Default)]
pub(super) struct LazyWholeSky(OnceLock<WholeSky>);

impl LazyWholeSky {
    pub(super) fn of(&self, map: &StarlightMap) -> &WholeSky {
        self.0.get_or_init(|| WholeSky::new(map))
    }
}

impl PartialEq for LazyWholeSky {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

fn galactic_to_icrs(sky: Harmonics) -> Harmonics {
    // Where each frame sees the pole of the other.
    let pole = [0.0, 0.0, 1.0];
    let celestial: Direction<Galactic> = Direction::<ICRS>::from_array(pole).to_frame();
    let galactic: Direction<ICRS> = Direction::<Galactic>::from_array(pole).to_frame();
    let distance = celestial.x().hypot(celestial.y()).atan2(celestial.z());
    Tilt::new(distance)
        .apply(&sky.with_azimuths_from(celestial.y().atan2(celestial.x())))
        .with_azimuths_from(PI - galactic.y().atan2(galactic.x()))
}

/// The axes of an observer at one instant: the pole is the zenith, and azimuths go from the
/// south through the east.
///
/// The declination of the zenith is taken as the geographic latitude, so that one tilt
/// serves every instant. The axis of the Earth moves among the stars, by 0.15° between 2000
/// and 2026, but scattering hides that.
#[derive(Debug, Clone, Copy)]
pub(super) struct Horizon<'a> {
    tilt: &'a Tilt,
    /// Right ascension of the zenith.
    zenith: Radians,
}

impl<'a> Horizon<'a> {
    pub(super) fn new(tilt: &'a Tilt, orientation: &Orientation) -> Self {
        Self {
            tilt,
            zenith: orientation.zenith(),
        }
    }

    pub(super) fn turn(&self, sky: &Harmonics) -> Harmonics {
        self.tilt
            .apply(&sky.clone().with_azimuths_from(self.zenith.value()))
    }
}

/// From the celestial pole to the zenith of an observer.
pub(super) fn zenith_from_pole(observer: Observer) -> f64 {
    FRAC_PI_2 - observer.lat.to::<Radian>().value()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::starlight::harmonics::test_support::{largest_difference, uniform};
    use crate::components::starlight::{StarlightPixel, StarlightProvenance};
    use crate::evaluator::Target;
    use crate::units::radiometry::{
        PhotonsPerSquareCentimeterNanosecondSteradian as BandPhotonRadiance, S10s,
    };
    use siderust::catalogs::observatories::{EL_PARANAL, ROQUE_DE_LOS_MUCHACHOS};
    use siderust::coordinates::spherical::direction;
    use siderust::healpix::{HealpixGrid, Nside};
    use siderust::qtty::Degrees;
    use tempoch::{Time, JD, TT, UTC};

    fn source(at: [f64; 3]) -> Harmonics {
        let [sky] = Harmonics::of([(at, [1.0])]);
        sky
    }

    /// A star moves with the axes, so its harmonics must be those of its new place.
    #[test]
    fn stars_follow_the_frames_of_siderust() {
        for (longitude, latitude) in [(0.0, 0.0), (123.0, 45.0), (250.0, -70.0)] {
            let galactic =
                direction::Galactic::new(Degrees::new(longitude), Degrees::new(latitude));
            let there = galactic.to_cartesian();
            let icrs: Direction<ICRS> = there.to_frame();
            let turned = galactic_to_icrs(source(there.as_array()));
            assert!(largest_difference(&turned, &source(icrs.as_array())) < 1e-9);

            let icrs: direction::ICRS = icrs.to_spherical();
            let target: Target = TransformFrame::to_frame(&icrs);
            for observatory in [&EL_PARANAL, &ROQUE_DE_LOS_MUCHACHOS] {
                let observer = observatory.geodetic();
                for time in ["1996-03-01T04:00:00Z", "2026-12-26T22:10:00Z"] {
                    let time = time.parse::<chrono::DateTime<chrono::Utc>>().unwrap();
                    let time = Time::<UTC>::from_chrono(time);
                    let orientation = Orientation::at(observer, time.to::<TT>().to::<JD>());
                    let seen = orientation.sight(target.into()).direction;
                    let [altitude, azimuth] =
                        [seen.alt(), seen.az()].map(|angle| angle.to::<Radian>().value());
                    let (z, radius) = altitude.sin_cos();
                    let azimuth = PI - azimuth;
                    let expected = source([radius * azimuth.cos(), radius * azimuth.sin(), z]);
                    let tilt = Tilt::new(zenith_from_pole(observer));
                    let actual = Horizon::new(&tilt, &orientation).turn(&turned);
                    // The axis of the Earth moves 0.0026 radians in 26 years, and an
                    // harmonic changes by its degree times that.
                    let error = largest_difference(&actual, &expected);
                    assert!(error < 0.02, "{longitude} {latitude} {time:?}: {error}");
                }
            }
        }
    }

    #[test]
    fn a_uniform_map_is_a_uniform_sky_and_comparing_maps_ignores_it() {
        let pixel =
            StarlightPixel::new(BandPhotonRadiance::new(0.5), S10s::new(2.0), S10s::new(3.0));
        let grid = HealpixGrid::ring(Nside::new(16).unwrap()).unwrap();
        let provenance =
            StarlightProvenance::new("t", "t", "t", "t", "t", "t", "t", "t", None::<String>);
        let map = StarlightMap::from_healpix(grid, vec![pixel; 3072], provenance).unwrap();
        let copy = map.clone();
        let sky = map.whole_sky();
        for (part, value) in sky.parts.iter().zip([0.5, 2.0, 3.0, 0.0, 0.0]) {
            let error = largest_difference(part, &uniform(value));
            // Pixels of equal weight are not an exact quadrature. This map is a small one.
            assert!(error <= 2e-3 * value, "{error}");
        }
        assert_eq!(map, copy);
    }
}
