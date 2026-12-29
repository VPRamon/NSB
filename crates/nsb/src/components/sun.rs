// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Vallés Puig, Ramon
//! Position of the Sun, shared by the components that need it.

use crate::evaluator::{HorizontalTarget, Orientation};
use crate::units::angular::Radians;
use siderust::coordinates::cartesian;
use siderust::coordinates::centers::{Geocentric, Heliocentric};
use siderust::coordinates::frames::EclipticMeanJ2000;
use siderust::ephemeris::{Ephemeris, Vsop87Ephemeris};
use siderust::qtty::{AstronomicalUnit, AstronomicalUnits, Radian};
use siderust::JulianDate;

/// Position of the Sun at one instant. It is the same for every direction and observer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SunPosition {
    /// Geocentric longitude in the mean ecliptic of J2000.0.
    pub longitude: Radians,
    /// Distance from the Earth.
    pub distance: AstronomicalUnits,
    geocentric: cartesian::Position<Geocentric, EclipticMeanJ2000, AstronomicalUnit>,
}

impl SunPosition {
    pub(crate) fn at(jd: JulianDate) -> Self {
        Self::opposite_to(Vsop87Ephemeris::earth_heliocentric(jd))
    }

    /// The Sun is opposite to the heliocentric position of the Earth.
    pub(crate) fn opposite_to(
        earth: cartesian::Position<Heliocentric, EclipticMeanJ2000, AstronomicalUnit>,
    ) -> Self {
        let direction = earth.to_spherical();
        Self {
            longitude: (direction.azimuth.to::<Radian>() + Radians::HALF_TURN).wrap_pos(),
            distance: direction.distance,
            geocentric: cartesian::Position::new(-earth.x(), -earth.y(), -earth.z()),
        }
    }

    /// Where an observer sees the Sun at that same instant, without refraction.
    pub(crate) fn seen_from(self, observer: &Orientation) -> HorizontalTarget {
        observer.position_of(self.geocentric).direction()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use siderust::bodies::Sun;

    #[test]
    fn longitude_agrees_with_the_barycentric_ephemeris() {
        // The upstream longitude comes from the barycentric Sun and Earth.
        for day in [2_437_300.5, 2_451_545.0, 2_460_000.25, 2_461_041.5] {
            let jd = JulianDate::new(day);
            let longitude = SunPosition::at(jd).longitude;
            let error = longitude.abs_separation(Sun::ecliptic_longitude_geocentric(jd));
            assert!(error < Radians::new(1.0e-8), "{error}");
        }
    }

    /// Low-precision formulas of the Astronomical Almanac: longitude in degrees, brought
    /// to the equinox of J2000.0, and distance in astronomical units.
    fn almanac_sun(jd: JulianDate) -> (f64, f64) {
        let days = jd.raw().value() - 2_451_545.0;
        let centuries = days / 36_525.0;
        let mean_longitude = 280.466_46 + 0.985_647_36 * days;
        let g = (357.529_11 + 0.985_600_28 * days).to_radians();
        let longitude_of_date = mean_longitude
            + 1.914_602 * g.sin()
            + 0.019_993 * (2.0 * g).sin()
            + 0.000_289 * (3.0 * g).sin();
        let precession = 1.397 * centuries + 0.000_31 * centuries * centuries;
        let distance = 1.000_14 - 0.016_71 * g.cos() - 0.000_14 * (2.0 * g).cos();
        (longitude_of_date - precession, distance)
    }

    #[test]
    fn sun_position_tracks_the_almanac_over_a_year() {
        let start = JulianDate::new(2_461_041.5); // 2026-01-01
        let mut distances = Vec::new();
        for day in 0..365 {
            let jd = start + siderust::qtty::Days::new(f64::from(day));
            let sun = SunPosition::at(jd);
            let (longitude, distance) = almanac_sun(jd);
            let error = sun.longitude.value().to_degrees() - longitude;
            let error = (error + 180.0).rem_euclid(360.0) - 180.0;
            assert!(error.abs() < 0.02, "day {day}: {error} deg");
            let error = sun.distance.value() - distance;
            assert!(error.abs() < 2.0e-4, "day {day}: {error} au");
            distances.push(sun.distance.value());
        }
        // Perihelion on 3 January and aphelion on 6 July.
        let day = |best: fn(f64, f64) -> bool| {
            (1..365).fold(0, |last, i| {
                if best(distances[i], distances[last]) {
                    i
                } else {
                    last
                }
            })
        };
        assert!((1..=4).contains(&day(|a, b| a < b)));
        assert!((184..=188).contains(&day(|a, b| a > b)));
    }
}
